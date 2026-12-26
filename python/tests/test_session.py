import json
import math
import time

import pytest

from motionstage import CallFailed, Host, HubProcess, LinkClosed, space
from motionstage.host import camera

from conftest import HUB


def stream(d, x=0.0):
    d.pose((x, 1.5, 0.0))
    time.sleep(0.004)


def operate(s, d, subject="cam1"):
    d.request("rig.grab", {"subject": subject})
    d.pose((0.0, 1.5, 0.0))
    d.request("rig.engage", {"on": True})


def test_pair_once_then_token(s):
    with pytest.raises(LinkClosed) as e:
        s.device(url=s.url.replace("code=", "code=x"))
    assert e.value.code == "pairing"
    d = s.device(device_id="phone-0001")
    assert d.token
    d.close()
    again = s.device(device_id="phone-0001", token=d.token)
    assert again.token is None and again.stage["name"] == "shot.fake"


def test_wrong_fingerprint_is_refused_before_the_code_is_sent(s):
    url = s.url
    fp = s.hub.info["fp"]
    with pytest.raises(LinkClosed) as e:
        s.device(url=url.replace(fp, "0" * 64))
    assert e.value.code == "fingerprint"


def test_everyone_sees_the_same_document(s):
    a, b = s.device("A"), s.device("B")
    a.request("rig.grab", {"subject": "cam1"})
    a.request("rig.config", {"scale": 5, "lock": {"roll": True}})
    a.request("channel.set", {"subject": "cam1", "channel": "focal", "value": 9999})
    # A call's effects arrive before its reply.
    assert a.stage["subjects"]["cam1"]["channels"]["focal"]["value"] == 300
    s.until(lambda: a.stage == b.stage == s.host.stage)
    assert b.stage["rigs"]["cam1"]["scale"] == 5 and b.stage["rigs"]["cam1"]["lock"]["roll"]


def test_motion_reaches_the_host_and_the_device_clock_comes_back(s):
    d = s.device()
    operate(s, d)
    s.host.take_poses()
    t0 = time.monotonic()
    x = [0.0]
    seen = []

    def push():
        x[0] = min(1.0, time.monotonic() - t0)
        stream(d, x[0])
        seen.extend(s.host.take_poses())

    s.until(lambda: seen and seen[-1].position[0] > 0.9, every=push)
    assert seen[-1].handle == s.host.handles["cam1"]
    lag = time.perf_counter_ns() // 1000 - seen[-1].t
    assert 0 < lag < 50_000


def test_two_operators_two_cameras_and_no_stealing(s):
    a, b = s.device("Ana"), s.device("Ben")
    operate(s, a, "cam1")
    with pytest.raises(CallFailed) as e:
        b.request("rig.grab", {"subject": "cam1"})
    assert e.value.code == "busy" and "Ana" in str(e.value)
    operate(s, b, "cam2")
    with pytest.raises(CallFailed):
        b.request("channel.set", {"subject": "cam1", "channel": "focal", "value": 50})
    handles = set()

    def push():
        stream(a, time.monotonic() % 1)
        stream(b, time.monotonic() % 1)
        handles.update(p.handle for p in s.host.take_poses())

    s.until(lambda: len(handles) == 2, every=push)
    a.request("rig.release")
    s.until(lambda: b.stage["rigs"]["cam1"]["operator"] is None)


def test_record_cut_review_edit_drop(s):
    d = s.device()
    operate(s, d)
    d.request("take.record")
    with pytest.raises(CallFailed):
        d.request("timeline.seek", {"frame": 3})
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > 1.0, every=lambda: stream(d, time.monotonic() - t0))
    take = d.request("take.cut")
    assert take["take"]["number"] == 1 and 23 <= take["take"]["frames"] <= 27
    data = s.host.request("take.get", {"take": take["id"]})
    xs = [p[0] for p in data["subjects"]["cam1"]["pose"]]
    assert xs[-1] > 0.7 and all(b >= a - 1e-3 for a, b in zip(xs, xs[1:]))
    assert len(data["subjects"]["cam1"]["channels"]["focal"]) == take["take"]["frames"]
    on_disk = list(s.takes.glob("*.mstake"))
    assert len(on_disk) == 1 and json.loads(on_disk[0].read_text())["name"] == "1A_T01"

    s.host.take_poses()
    d.request("take.play", {"take": take["id"]})
    assert d.stage["rigs"]["cam1"]["engaged"] is False
    played = []
    s.until(lambda: len(played) > 10, every=lambda: played.extend(s.host.take_poses()))
    d.request("rig.engage", {"on": True})
    assert d.stage["timeline"]["take"] is None and d.stage["timeline"]["state"] == "stopped"

    d.request("take.edit", {"take": take["id"], "name": "Hero", "rating": 1})
    assert d.stage["takes"][take["id"]]["name"] == "Hero"
    d.request("take.drop", {"take": take["id"]})
    assert not list(s.takes.glob("*.mstake")) and len(list((s.takes / "trash").iterdir())) == 1


def test_a_dropped_operator_keeps_the_camera_while_reconnecting(s):
    d = s.device(device_id="phone-0001")
    operate(s, d)
    d.close()
    s.devices.remove(d)
    s.until(lambda: s.host.stage["clients"]["phone-0001"]["online"] is False)
    assert s.host.stage["rigs"]["cam1"]["operator"] == "phone-0001"
    again = s.device(device_id="phone-0001", token=d.token)
    s.host.take_poses()
    # Tracking restarted somewhere else entirely. The camera must not jump.
    again.pose((50.0, 9.0, 50.0))
    p = s.until(s.host.take_poses, every=lambda: again.pose((50.0, 9.0, 50.0)))
    assert max(abs(v) for v in p[0].position) < 0.01


def test_host_calls_are_forwarded_and_errors_come_back(s):
    d = s.device()

    def on_call(method, p, who):
        assert who == d.client_id
        if method == "host.pick":
            return {"hit": True, "depth": p["u"] * 10}
        raise ValueError("boom")

    s.host.on_call = on_call
    box = []
    d.call("host.pick", {"subject": "cam1", "u": 0.5, "v": 0.5}, lambda r, e: box.append(r))
    d.call("host.nope", {}, lambda r, e: box.append(e))
    s.until(lambda: len(box) == 2)
    assert box[0]["depth"] == 5 and box[1].code == "host_error"


def test_live_view_reaches_every_viewer(s):
    a, b = s.device("A"), s.device("B")
    got = {"a": [], "b": []}
    a.on_video, b.on_video = got["a"].append, got["b"].append
    a.request("view.open", {"subject": "cam1", "height": 360, "fps": 30})
    b.request("view.open", {"subject": "cam1", "height": 360, "fps": 30})
    s.until(lambda: s.host.stage["views"].get("cam1", {}).get("viewers") == 2)
    w, h, n = 640, 360, [0]
    img = bytearray(b"\x40\x80\xc0\xff" * (w * h))

    def draw():
        if s.host.can_send_pixels:
            n[0] += 1
            s.host.send_pixels(s.host.handles["cam1"], w, h, img, t=n[0], bottom_up=True)
        time.sleep(0.01)

    s.until(lambda: len(got["a"]) > 10 and len(got["b"]) > 10, every=draw)
    for frames in got.values():
        assert frames[0].key and (frames[0].width, frames[0].height) == (640, 360)
        assert frames[0].t < frames[-1].t
    late = s.device("Late")
    seen = []
    late.on_video = seen.append
    late.request("view.open", {"subject": "cam1", "height": 360, "fps": 30})
    s.until(lambda: seen, every=draw)
    assert seen[0].key, "a late viewer must start on a keyframe"
    for d in (a, b, late):
        d.request("view.close", {"subject": "cam1"})
    s.until(lambda: s.host.stage["views"] == {})


def test_sticks_marks_and_home(s):
    d = s.device()
    operate(s, d)
    mark = d.request("mark.set", {"subject": "cam1", "name": "Wide"})["id"]
    d.request("rig.drive", {"move": [0, 0, -2], "turn": 0})
    last = []
    s.until(lambda: last and last[-1].position[2] < -0.5, every=lambda: last.extend(s.host.take_poses()))
    d.request("rig.drive", {"move": [0, 0, 0], "turn": 0})
    d.request("mark.go", {"subject": "cam1", "id": mark})
    s.until(lambda: last and abs(last[-1].position[2]) < 0.01,
            every=lambda: (stream(d), last.extend(s.host.take_poses())))


def test_marks_and_timed_moves_on_any_channel(s):
    d = s.device()
    operate(s, d)
    focus = lambda: d.stage["subjects"]["cam1"]["channels"]["focus"]
    d.request("channel.set", {"subject": "cam1", "channel": "focus", "value": 2})
    assert d.request("channel.mark", {"subject": "cam1", "channel": "focus"})["id"] == "1"
    assert d.request("channel.mark", {"subject": "cam1", "channel": "focus", "value": 8})["id"] == "2"
    assert focus()["marks"] == {"1": 2, "2": 8}
    d.request("channel.go", {"subject": "cam1", "channel": "focus", "value": 8, "time": 1})
    start, seen, when = time.monotonic(), [], []
    s.until(lambda: focus()["value"] == 8, every=lambda: (seen.append(focus()["value"]), when.append(time.monotonic() - start)))
    assert len(set(seen)) > 10 and seen == sorted(seen), "a move is smooth and never turns back"
    # Halfway in time is halfway along the engraved scale, 4 m. On an even scale it would be there after 0.39 s.
    assert next(t for t, v in zip(when, seen) if v >= 4) == pytest.approx(0.5, abs=0.07)
    # Touching the ring stops a move.
    d.request("channel.go", {"subject": "cam1", "channel": "focus", "value": 2, "time": 5})
    d.request("channel.set", {"subject": "cam1", "channel": "focus", "value": 6})
    time.sleep(0.1)
    d.poll()
    assert focus()["value"] == 6
    d.request("channel.unmark", {"subject": "cam1", "channel": "focus", "id": "1"})
    assert d.request("channel.mark", {"subject": "cam1", "channel": "focus"})["id"] == "1", "the free number is used again"
    # An artist changing the lens in the DCC does not wipe the marks.
    s.host.request("subject.put", {"id": "cam1", "subject": dict(s.host.stage["subjects"]["cam1"], name="Hero")})
    s.until(lambda: d.stage["subjects"]["cam1"]["name"] == "Hero")
    assert focus()["marks"] == {"1": 6, "2": 8}


def test_focus_modes(s):
    d = s.device()
    operate(s, d)
    focus = lambda: d.stage["subjects"]["cam1"]["focus"]
    assert focus()["mode"] == "manual"
    with pytest.raises(CallFailed) as e:
        d.request("focus.set", {"subject": "cam1", "mode": "auto"})
    assert e.value.code == "unsupported"
    s.host.publish("shot.fake", s.host.stage["subjects"], None, str(s.takes), can=["pick", "focus"])
    d.request("focus.set", {"subject": "cam1", "mode": "auto"})
    s.host.request("focus.set", {"subject": "cam1", "target": "Ana", "at": [0.4, 0.3], "depth": 5})
    s.until(lambda: focus() == {"mode": "auto", "target": "Ana", "at": [0.4, 0.3]})
    d.request("channel.set", {"subject": "cam1", "channel": "focus", "value": 4})
    assert focus() == {"mode": "manual", "target": "", "at": None}, "a hand on the ring takes over"
    s.host.request("focus.set", {"subject": "cam1", "depth": 9})
    s.until(lambda: d.stage == s.host.stage)
    assert d.stage["subjects"]["cam1"]["channels"]["focus"]["value"] == 4, "too late"
    d.request("focus.set", {"subject": "cam1", "mode": "off"})
    assert focus()["mode"] == "off"
    s.host.on_call = lambda m, p, who: {"hit": True, "depth": 3, "name": "Ben"}
    box = []
    d.call("host.track", {"subject": "cam1", "u": 0.5, "v": 0.5}, lambda r, e: box.append(r))
    s.until(lambda: box)
    assert focus()["mode"] == "track" and focus()["target"] == "Ben"


def test_asking_for_a_camera(s):
    a, b = s.device("Ana"), s.device("Ben")
    operate(s, a)
    rig = lambda d: d.stage["rigs"]["cam1"]
    b.request("rig.ask", {"subject": "cam1"})
    s.until(lambda: rig(a)["asking"] == b.client_id)
    a.request("rig.answer", {"give": False})
    s.until(lambda: rig(b)["asking"] is None)
    assert rig(b)["operator"] == a.client_id
    b.request("rig.ask", {"subject": "cam1"})
    a.request("rig.answer", {"give": True})
    s.until(lambda: rig(b)["operator"] == b.client_id)
    a.request("rig.ask", {"subject": "cam1"})
    b.request("rig.release")
    s.until(lambda: rig(a)["operator"] == a.client_id)
    # A holder who dropped off the network cannot answer.
    a.close()
    s.devices.remove(a)
    s.until(lambda: not b.stage["clients"][a.client_id]["online"])
    b.request("rig.ask", {"subject": "cam1"})
    assert rig(b)["operator"] == b.client_id


def record(s, d, seconds=0.3, during=None):
    d.request("take.record")
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > seconds, every=lambda: (stream(d), during and during()))
    return d.request("take.cut")


def test_slate_names_and_numbers_takes(s):
    d = s.device()
    operate(s, d)
    assert d.stage["slate"] == {"scene": 1, "shot": "A", "take": 1}
    d.request("slate.set", {"scene": 24, "shot": "B"})
    first = record(s, d)["take"]
    second = record(s, d)["take"]
    assert [first["name"], second["name"]] == ["24B_T01", "24B_T02"]
    local = time.localtime()
    assert abs(second["tc"] - (local.tm_hour * 3600 + local.tm_min * 60 + local.tm_sec)) < 3
    d.request("slate.set", {"shot": "C"})
    assert d.stage["slate"]["take"] == 1
    d.request("slate.set", {"shot": "B"})
    assert d.stage["slate"]["take"] == 3, "coming back to a shot carries on counting"
    d.request("slate.set", {"take": 9})
    assert record(s, d)["take"]["name"] == "24B_T09"
    with pytest.raises(CallFailed):
        d.request("slate.set", {"shot": "b/"})


def test_a_take_keeps_changes_to_things_nobody_holds(s):
    d = s.device()
    operate(s, d)
    s.host.put("gate", {"name": "Gate", "kind": "object", "channels": {"prop:height": {"label": "Height", "value": 100, "min": 0, "max": 100}}})
    s.until(lambda: "gate" in d.stage["subjects"])
    t0 = time.monotonic()
    once = []

    def close_gate():
        if time.monotonic() - t0 > 0.25 and not once:
            once.append(d.request("channel.set", {"subject": "gate", "channel": "prop:height", "value": 20}))

    take = record(s, d, 0.6, close_gate)
    data = d.request("take.get", {"take": take["id"]})["subjects"]["gate"]
    v = data["channels"]["prop:height"]
    assert data["pose"] == [] and v[0] == 100 and v[-1] == 20 and len(v) == take["take"]["frames"]
    # Playing it back moves the gate, and closing the take puts it back.
    d.request("channel.set", {"subject": "gate", "channel": "prop:height", "value": 70})
    height = lambda: d.stage["subjects"]["gate"]["channels"]["prop:height"]["value"]
    d.request("take.play", {"take": take["id"]})
    s.until(lambda: height() == 20)
    d.request("take.close")
    assert height() == 70 and d.stage["timeline"]["take"] is None


def test_closing_a_take_returns_the_camera(s):
    d = s.device()
    operate(s, d)
    d.request("take.record")
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > 0.4, every=lambda: stream(d, time.monotonic() - t0))
    take = d.request("take.cut")
    last = []
    s.until(lambda: last and last[-1].position[0] > 2.5, every=lambda: (stream(d, 3.0), last.extend(s.host.take_poses())))
    d.request("take.play", {"take": take["id"]})
    s.until(lambda: last[-1].position[0] < 1, every=lambda: last.extend(s.host.take_poses()))
    d.request("take.close")
    s.until(lambda: last[-1].position[0] > 2.5, every=lambda: last.extend(s.host.take_poses()))


def test_takes_say_what_went_wrong(s):
    d = s.device()
    operate(s, d)
    assert record(s, d)["take"]["flag"] == ""
    d.request("take.record")
    d.request("take.flag", {"why": "Tracking weak"})
    assert d.request("take.cut")["take"]["flag"].startswith("Tracking weak at ")
    d.request("take.record")
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > 0.7, every=lambda: stream(d))
    time.sleep(0.6)
    d.pose((0, 1.5, 0))
    time.sleep(0.05)
    assert d.request("take.cut")["take"]["flag"].startswith("Motion dropped out at ")


def test_recording_can_stop_with_the_scene(s):
    d = s.device()
    operate(s, d)
    d.request("timeline.set", {"start": 1, "end": 12, "autocut": True})
    d.request("take.record")
    s.until(lambda: d.stage["timeline"]["state"] == "stopped", every=lambda: stream(d))
    take, = d.stage["takes"].values()
    assert 12 <= take["frames"] <= 14
    d.request("timeline.set", {"autocut": False})
    assert record(s, d, 0.9)["take"]["frames"] > 19, "or it keeps rolling past the end"


def test_a_take_has_a_picture(s):
    d = s.device()
    operate(s, d)
    d.request("view.open", {"subject": "cam1", "height": 360, "fps": 30})
    img = bytearray(b"\x40\x80\xc0\xff" * (640 * 360))

    def draw():
        if s.host.can_send_pixels:
            s.host.send_pixels(s.host.handles["cam1"], 640, 360, img)
        time.sleep(0.01)

    # A video encoder can take half a second to make its first picture.
    seen = []
    d.on_video = seen.append
    s.until(lambda: seen, every=draw)
    take = record(s, d, 0.4, draw)
    import base64
    b = base64.b64decode(d.request("take.thumb", {"take": take["id"]})["picture"])
    assert b[3] == 1 and int.from_bytes(b[4:6], "big") == 640, "one keyframe with its size"
    d.request("view.close", {"subject": "cam1"})
    s.until(lambda: not s.host.stage["views"])
    assert d.request("take.thumb", {"take": record(s, d)["id"]})["picture"] is None


def test_hub_exits_with_its_parent_and_saves_the_running_take(s):
    d = s.device()
    operate(s, d)
    d.request("take.record")
    time.sleep(0.2)
    s.hub.process.stdin.close()
    s.hub.process.wait(timeout=3)
    assert len(list(s.takes.glob("*.mstake"))) == 1


def test_the_hub_ignores_what_it_does_not_know(s):
    """Newer apps and hosts say things this hub has never heard of."""
    d = s.device()
    assert d.welcome["version"] and s.host.welcome["version"]
    for link in (d, s.host):
        link._send(9, b"a kind from the future")
        link._json({"t": "hologram", "id": 3})
        link._json({"t": "call", "m": "rig.teleport", "p": 5})
        with pytest.raises(CallFailed) as e:
            link.request("rig.teleport", {"to": "the moon"})
        assert e.value.code == "unknown"
    d.request("rig.grab", {"subject": "cam1", "gently": True})
    s.host.request("subject.put", {"id": "cam9", "subject": dict(camera("Odd"), smell="roses")})
    s.until(lambda: "cam9" in d.stage["subjects"])


def test_only_one_host(s):
    with pytest.raises(LinkClosed) as e:
        Host("Other", s.hub.info)
    assert e.value.code == "host_taken"


def test_z_up_conversion_round_trips_and_keeps_cameras_level():
    p, q = space.to_z_up((1, 2, 3), (0, 0, 0, 1))
    assert p == (1, -3, 2)
    # A level camera looking down stage -Z looks along +Y in a Z-up world: Rx(90).
    assert q[0] == pytest.approx(math.sqrt(0.5)) and q[3] == pytest.approx(math.sqrt(0.5))
    p2, q2 = space.from_z_up(p, q)
    assert p2 == (1, 2, 3) and q2 == pytest.approx((0, 0, 0, 1))


def test_a_watcher_knows_where_the_camera_is(s):
    h = s.host.handles["cam1"]
    s.host.send_pose(h, 1, 0, (1, 2, 3), (0, 0, 0, 1))
    time.sleep(0.1)
    d = s.device()
    d.request("view.open", {"subject": "cam1", "height": 360, "fps": 5})
    at = {}

    def look():
        at.update({p.handle: tuple(p.position) for p in d.take_poses()})

    s.until(lambda: at.get(h) == (1, 2, 3), every=look)
    # It hears a few positions a second, and always the last one.
    for i in range(20):
        s.host.send_pose(h, 2 + i, 0, (i, 0, 0), (0, 0, 0, 1))
        time.sleep(0.004)
    s.until(lambda: at.get(h) == (19, 0, 0), every=look)


def test_a_machine_follows_every_movement(s):
    """A camera head or a motion base wants all of it, on time, and no pictures."""
    h = s.host.handles["cam1"]
    d = s.device("Buck")
    assert d.request("motion.open", {"subject": "cam1"}) == {"handle": h}
    s.until(lambda: s.host.stage["motion"] == {"cam1": 1})
    assert s.host.stage["views"] == {}  # nobody has to render anything
    got = []

    def look():
        got.extend((p.t, p.position[0], d.hub_now()) for p in d.take_poses() if p.handle == h)

    # The scene moves it.
    sent = [0]
    for i in range(1, 61):
        sent.append(d.hub_now())
        s.host.send_pose(h, i, 0, (i, 0, 0), (0, 0, 0, 1))
        time.sleep(0.008)
        look()
    s.until(lambda: got and got[-1][1] == 60, every=look)
    assert len(got) > 45, "%d of 60 arrived" % len(got)
    assert all(a[0] < b[0] and a[1] < b[1] for a, b in zip(got, got[1:]))
    middle = lambda all: sorted(all)[len(all) // 2]
    assert -2_000 < middle([t - sent[int(x)] for t, x, _ in got]) < 10_000, "the time in a pose is when it moved, in hub time"
    look_every = middle([b - a for a, b in zip(sent[1:], sent[2:])])  # a busy computer sleeps a lot longer than 8 ms
    assert middle([now - t for t, _, now in got]) < 15_000 + look_every, "it arrives right away"
    # Standing still, it hears the same place about once a second.
    got.clear()
    s.until(lambda: len(got) == 2, every=look)
    assert got[0][1] == got[1][1] == 60 and 700_000 < got[1][0] - got[0][0] < 1_300_000
    # A phone moves it.
    a = s.device("Phone")
    operate(s, a)
    got.clear()
    t0 = time.monotonic()
    steps = []
    s.until(lambda: time.monotonic() - t0 > 0.6, every=lambda: (steps.append(1), stream(a, time.monotonic() - t0), look()))
    assert len(got) > 0.7 * len(steps) and got[-1][1] > 60.4
    d.request("motion.close", {"subject": "cam1"})
    s.until(lambda: s.host.stage["motion"] == {})
    d.take_poses()
    stream(a, 5)
    time.sleep(0.05)
    assert not d.take_poses()
    # It is forgotten when the machine leaves.
    d.request("motion.open", {"subject": "cam1"})
    d.close()
    s.until(lambda: s.host.stage["motion"] == {}, timeout=7)


def test_a_device_that_comes_back_starts_with_a_clean_slate(s):
    """It can be back before the hub noticed that it was gone."""
    d = s.device("Buck")
    d.request("motion.open", {"subject": "cam1"})
    d.request("view.open", {"subject": "cam1", "height": 180, "fps": 10})
    s.until(lambda: s.host.stage["motion"] and s.host.stage["views"])
    again = s.device("Buck", device_id=d.client_id, token=d.token)
    assert again.stage["motion"] == {} == again.stage["views"]
    s.until(lambda: s.host.stage["motion"] == {} == s.host.stage["views"])


def test_a_hub_that_cannot_start_says_why(tmp_path):
    (tmp_path / "file").write_text("")
    with pytest.raises(RuntimeError, match="did not start. cannot create .*file"):
        HubProcess(HUB, data_dir=tmp_path / "file/data")
