# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""Tests your DCC integration with a pretend phone.

    pip install "motionstage[device]"
    python -m motionstage.check "motionstage://192.168.1.5:7788?fp=...&code=123456"

Start your host first and give this the pairing link. Use a scene you can throw away: it moves the
first camera, records a take, turns it into keyframes and adds a camera, if your host can do those.
It takes about 15 seconds. The exit code is 0 when there is nothing to fix.
"""
import collections
import math
import statistics
import sys
import time

from .device import Device
from .link import CallFailed, LinkClosed

OK, FIX, NOTE = "ok", "FIX", "note"
Finding = collections.namedtuple("Finding", "level about text")
WELL_KNOWN = ("focal", "focus", "fstop", "sensor")


def _now():
    return time.monotonic_ns() // 1000


class Checker:
    def __init__(self, device, say=None):
        self.d = device
        self.say = say or (lambda f: None)
        self.found = []
        self.pictures = collections.defaultdict(list)  # handle -> [(when it came, picture)]
        self.sent = set()  # the t of every pose
        self.where = {}  # handle -> where the hub says a watched camera is
        self.tilt = {}  # handle -> how far it looks up, in radians
        self.pitch = 0.0  # how far the phone looks up
        self.moved = 0.0
        device.on_video = lambda v: self.pictures[v.handle].append((_now(), v))

    # -- small tools ---------------------------------------------------------

    def tell(self, level, about, text):
        f = Finding(level, about, text)
        self.found.append(f)
        self.say(f)

    def wait(self, seconds, check=lambda: False, fly=False):
        """Until `check` is true. `fly` walks the camera meanwhile, otherwise a held one stays put."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.d.poll()
            if self.d.closed:
                raise LinkClosed(self.d.closed)
            for p in self.d.take_poses():
                x, y, z, w = p.rotation
                self.where[p.handle] = p.position
                self.tilt[p.handle] = math.asin(max(-1.0, min(1.0, 2 * (w * x - y * z))))
            if check():
                return True
            if fly:
                self.moved += 1 / 60
            t, a = _now(), 0.3 * math.sin(self.moved * 1.3)
            self.sent.add(t)
            sy, cy, sx, cx = math.sin(a / 2), math.cos(a / 2), math.sin(self.pitch / 2), math.cos(self.pitch / 2)
            self.d.pose((0.8 * math.sin(self.moved), 0.2 * math.sin(self.moved * 2), 0.0), (cy * sx, sy * cx, -sy * sx, cy * cx), t)
            time.sleep(1 / 60)
        return check()

    def subject(self, sid):
        return self.d.stage["subjects"].get(sid) or {}

    def value(self, sid, name):
        return self.subject(sid)["channels"][name]["value"]

    def since(self, sid, t):
        return [(at, v) for at, v in list(self.pictures[self.subject(sid)["handle"]]) if at >= t]

    # -- the checks ----------------------------------------------------------

    def run(self):
        try:
            self.all()
        except LinkClosed as e:
            self.tell(FIX, "Connection", "The hub went away during the check: %s" % e)
        return self.found

    def all(self):
        cams = self.scene()
        if not cams or not self.answers():
            return
        cam = cams[0]
        try:
            self.d.request("rig.grab", {"subject": cam})
        except CallFailed as e:
            return self.tell(FIX, "Camera", "%s. Nobody else can fly the camera during the check" % e)
        self.seen = False
        for step in (self.picture, self.motion, self.lens, self.timeline, self.can, self.take, self.several):
            step(cam)
            self.wait(0.05)
            if not (self.d.stage.get("host") or {}).get("online"):
                return self.tell(FIX, "Host", "It lost its connection to the hub just now. Its own log should say why")
        self.d.request("rig.release")

    def scene(self):
        self.d.poll()
        host, subjects, t = self.d.stage.get("host"), self.d.stage["subjects"], self.d.stage["timeline"]
        if not host or not host["online"]:
            self.tell(FIX, "Host", "The hub is running but no host is connected to it")
            return []
        cams = [k for k, s in subjects.items() if s["kind"] == "camera"]
        if not cams:
            self.tell(FIX, "Scene", "There is no camera. Publish at least one subject with the kind `camera`")
            return []
        bad = []
        for sid, s in subjects.items():
            who = s["name"] or sid
            if not s["name"]:
                bad.append("%s has no name" % sid)
            if s["kind"] == "camera" and not 0.3 < s["aspect"] < 5:
                bad.append("%s has an aspect of %g. It is width divided by height" % (who, s["aspect"]))
            for name, c in s["channels"].items():
                if not c["label"]:
                    bad.append("%s of %s has no label" % (name, who))
                if not c["min"] < c["max"]:
                    bad.append("%s of %s goes from %g to %g, so its wheel cannot turn" % (name, who, c["min"], c["max"]))
                elif not c["min"] <= c["value"] <= c["max"]:
                    bad.append("%s of %s is %g, outside its own range of %g to %g" % (name, who, c["value"], c["min"], c["max"]))
        if not t["fps"] > 0 or t["end"] < t["start"]:
            bad.append("the timeline runs from %g to %g at %g fps" % (t["start"], t["end"], t["fps"]))
        for b in bad:
            self.tell(FIX, "Scene", b[0].upper() + b[1:])
        if not bad:
            self.tell(OK, "Scene", "%s, %d camera%s, %d subject%s in all" % (
                host["app"], len(cams), "s"[:len(cams) != 1], len(subjects), "s"[:len(subjects) != 1]))
        missing = [n for n in WELL_KNOWN if n not in subjects[cams[0]]["channels"]]
        if missing:
            self.tell(NOTE, "Scene", "%s has no %s. The app leaves those wheels out" % (subjects[cams[0]]["name"], ", ".join(missing)))
        return cams

    def answers(self):
        took = []
        for _ in range(8):
            t = time.monotonic()
            try:
                self.d.request("host.no-such-method", timeout=3)
                self.tell(FIX, "Calls", "It said yes to a method that does not exist. Answer those with an error")
                return True
            except CallFailed:
                took.append(time.monotonic() - t)
            except TimeoutError:
                self.tell(FIX, "Calls", "A call got no answer for 3 seconds. Poll all the time, and answer methods you do not know with an error")
                return False
        ms = statistics.median(took) * 1000
        if ms > 60:
            self.tell(NOTE, "Calls", "Answers take %d ms. Poll more often, every 4 ms is good" % ms)
        else:
            self.tell(OK, "Calls", "Answered in %.0f ms" % ms)
        return True

    def picture(self, cam):
        self.d.request("view.open", {"subject": cam, "height": 360, "fps": 30})
        t = _now()
        if not self.wait(5, lambda: self.since(cam, t)):
            return self.tell(FIX, "Picture", "None came in 5 seconds. Send pixels for every camera in `views`")
        self.seen = True
        at, v = self.since(cam, t)[0]
        want, got = self.subject(cam)["aspect"], v.width / v.height
        if abs(got / want - 1) > 0.03:
            self.tell(FIX, "Picture", "It is %d x %d, but the camera's aspect says %.2f. The app frames shots with the aspect" % (v.width, v.height, want))
        else:
            self.tell(OK, "Picture", "%d x %d, the first one after %d ms" % (v.width, v.height, (at - t) / 1000))

    def motion(self, cam):
        if not self.seen:
            return
        # A camera tilts as far as the phone does. Hold the phone like the camera, so it keeps looking at the scene.
        self.pitch = self.tilt.get(self.subject(cam)["handle"], 0.0)
        self.wait(0.1)
        self.d.request("rig.engage", {"on": True})
        self.wait(0.6)
        t = _now()
        self.wait(0.8)
        still = [len(v.data) for _, v in self.since(cam, t) if not v.key]
        t = _now()
        self.wait(2.5, fly=True)
        seen = self.since(cam, t)
        if len(seen) < 5:
            self.tell(FIX, "Motion", "Only %d pictures came while the camera moved" % len(seen))
        else:
            rate = (len(seen) - 1) / max(1e-3, (seen[-1][0] - seen[0][0]) / 1e6)
            stamped = [(at, v.t) for at, v in seen if v.t]
            real = [at - s for at, s in stamped if s in self.sent]
            moving = statistics.median([len(v.data) for _, v in seen if not v.key] or [0])
            if not stamped:
                self.tell(FIX, "Motion", "No picture says which pose it shows. Pass on the `t` of the pose, or the app cannot measure the delay")
            elif len(real) < len(stamped) / 2:
                self.tell(FIX, "Motion", "The `t` on the pictures does not come from any pose. Copy it from the pose, do not make your own")
            elif len(still) > 3 and moving < 1.5 * statistics.median(still):
                self.tell(FIX, "Motion", "The picture does not change when the camera moves. Apply what `take_poses` returns before you render. "
                          "If the camera looks at nothing, point it at something and check again")
            else:
                ms = statistics.median(real) / 1000
                slow = ms > 120 or rate < 20
                self.tell(NOTE if slow else OK, "Motion", "%.0f pictures a second, %.0f ms from a movement to its picture%s" % (
                    rate, ms, ". That feels slow in the hand" if slow else ""))
        # A host that did not apply the pose sends its own old one as soon as nobody flies the camera.
        self.wait(0.6)
        handle = self.subject(cam)["handle"]
        left = self.where.get(handle)
        self.d.request("rig.engage", {"on": False})
        self.wait(1.0)
        jump = math.dist(left, self.where[handle]) if left else 0
        if jump > 0.02:
            self.tell(FIX, "Hold", "The camera jumped %.2f m when it was let go. Apply every pose, and only send your own when somebody moved the camera in your DCC" % jump)
        else:
            self.tell(OK, "Hold", "The camera stays where it was let go")

    def lens(self, cam):
        names = [n for n in WELL_KNOWN[:3] if n in self.subject(cam)["channels"]]
        if self.subject(cam)["focus"]["mode"] != "manual":
            names = [n for n in names if n != "focus"]
        if not names:
            return
        before = {n: self.value(cam, n) for n in names}
        want = {}
        for n in names:
            c = self.subject(cam)["channels"][n]
            want[n] = before[n] * 1.25 if before[n] * 1.25 < c["max"] else (before[n] + c["min"]) / 2
            self.d.request("channel.set", {"subject": cam, "channel": n, "value": want[n]})
        self.wait(1.0)
        back = [n for n in names if abs(self.value(cam, n) - want[n]) > 0.02 * abs(want[n])]
        for n in back:
            self.tell(FIX, "Lens", "%s was set to %.4g and went to %.4g by itself. Take over what `on_patch` tells you before you `put` the camera again" % (
                self.subject(cam)["channels"][n]["label"], want[n], self.value(cam, n)))
        if not back:
            self.tell(OK, "Lens", "%s stay where they are set" % ", ".join(names))
        for n in names:
            self.d.request("channel.set", {"subject": cam, "channel": n, "value": before[n]})

    def timeline(self, _cam):
        t = self.d.stage["timeline"]
        before, want = t["frame"], t["start"] + max(1, (t["end"] - t["start"]) // 3)
        self.d.request("timeline.seek", {"frame": want})
        self.wait(0.6)
        if abs(self.d.frame_now() - want) > 0.5:
            self.tell(FIX, "Timeline", "It was put on frame %g and went to %g by itself. Do not send back a frame you were just told to show" % (want, self.d.frame_now()))
        else:
            self.d.request("timeline.play")
            self.wait(0.7)
            if self.d.stage["timeline"]["state"] == "playing":
                self.tell(OK, "Timeline", "Seeks and plays")
            else:
                self.tell(FIX, "Timeline", "Playing stopped by itself. Follow the hub's clock while it plays, do not `seek`")
        self.d.request("timeline.pause")
        self.d.request("timeline.seek", {"frame": before})

    def ask(self, name, params, timeout=5.0):
        """One of the calls in `can`. Returns the answer, or None after saying what was wrong."""
        try:
            r = self.d.request("host." + name, params, timeout)
            if isinstance(r, dict):
                return r
            self.tell(FIX, name, "The answer has to be an object, this was %r" % (r,))
        except CallFailed as e:
            self.tell(FIX, name, "It is in `can` but failed: %s" % e)
        except TimeoutError:
            self.tell(FIX, name, "It is in `can` but gave no answer in %d seconds" % timeout)

    def can(self, cam):
        able = self.d.stage["host"]["can"]
        for name in ("pick", "track"):
            r = self.ask(name, {"subject": cam, "u": 0.5, "v": 0.5}) if name in able else None
            if r is None:
                continue
            depth = r.get("depth")
            if not isinstance(r.get("hit"), bool):
                self.tell(FIX, name, "The answer needs `hit`, true or false")
            elif r["hit"] and name == "pick" and not (isinstance(depth, (int, float)) and depth > 0):
                self.tell(FIX, name, "A hit needs a `depth` in metres in front of the camera, this one has %r" % (depth,))
            else:
                self.tell(OK, name, "Hit %s" % (r.get("name") or "something") if r["hit"] else "Nothing in the middle of the picture, so try it by hand too")
        if "focus" in able:
            try:
                for mode in ("off", "auto", "manual"):
                    self.d.request("focus.set", {"subject": cam, "mode": mode})
                    self.wait(0.3)
                now = self.subject(cam)["focus"]["mode"]
                self.tell(OK if now == "manual" else FIX, "focus", "Takes every mode" if now == "manual" else "It was set to manual and went to %s by itself" % now)
            except CallFailed as e:
                self.tell(FIX, "focus", str(e))
        elif "track" in able:
            self.d.request("focus.set", {"subject": cam, "mode": "manual"})
        if "camera" in able:
            had = set(self.d.stage["subjects"])
            if self.ask("camera", {"from": cam}) is not None:
                if self.wait(2, lambda: set(self.d.stage["subjects"]) - had):
                    self.tell(OK, "camera", "Added one")
                else:
                    self.tell(FIX, "camera", "It said yes, but no new camera showed up. `put` it on the stage")
        if "restart" in able:
            self.tell(NOTE, "restart", "Not checked, try it from the hub page")

    def take(self, cam):
        self.d.request("rig.engage", {"on": True})
        self.wait(0.2)
        try:
            self.d.request("take.record")
            self.wait(1.2, fly=True)
            cut = self.d.request("take.cut")
        except (CallFailed, TimeoutError) as e:
            return self.tell(FIX, "Take", "Could not record: %s" % e)
        finally:
            self.d.request("rig.engage", {"on": False})
        tid = cut["id"]
        self.wait(0.5)
        full = self.d.request("take.get", {"take": tid})
        if not (full["subjects"].get(cam) or {}).get("pose"):
            self.tell(FIX, "Take", "It has no motion of the camera")
        else:
            self.tell(OK, "Take", "%d frames with the camera moving" % full["frames"])
        if "bake" in self.d.stage["host"]["can"] and self.ask("bake", {"take": tid}, 30.0) is not None:
            self.tell(OK, "bake", "Said yes. Check that the keyframes are there")
        self.d.request("take.drop", {"take": tid})

    def several(self, cam):
        cams = [cam] + [k for k, s in self.d.stage["subjects"].items() if s["kind"] == "camera" and k != cam][:1]
        if len(cams) < 2 or not self.seen:
            return
        for c in cams:
            self.d.request("view.open", {"subject": c, "height": 240, "fps": 30})
        self.wait(0.5)
        t = _now()
        self.wait(1.5, fly=True)
        n = [len(self.since(c, t)) for c in cams]
        for c in cams:
            self.d.request("view.close", {"subject": c})
        if min(n) * 4 < max(n):
            self.tell(FIX, "Two cameras", "One got %d pictures and the other %d. Render the one that has waited longest" % (max(n), min(n)))
        elif max(n):
            self.tell(OK, "Two cameras", "Both get pictures")


def check(url, say=None):
    """Returns a list of findings. Anything with the level FIX needs work."""
    d = Device(url, "Integration check")
    try:
        return Checker(d, say).run()
    finally:
        d.close()


def main(args):
    if len(args) != 1 or args[0] in ("-h", "--help"):
        sys.exit(__doc__)
    try:
        found = check(args[0], lambda f: print("%-5s %-12s %s" % f, flush=True))
    except (LinkClosed, KeyError) as e:
        sys.exit("Could not connect: %s" % e)
    n = sum(f.level == FIX for f in found)
    print("\nNothing to fix." if not n else "\n%d thing%s to fix." % (n, "s"[:n != 1]))
    sys.exit(n > 0)


if __name__ == "__main__":
    main(sys.argv[1:])
