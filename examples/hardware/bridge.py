#!/usr/bin/env python3
"""Puts an Arduino on a MotionStage stage. Runs on a Raspberry Pi, a Mac or any Linux computer.

    scene to machine    how an object leans and bounces moves a motion base
    machine to scene    knobs turn values of the scene, like the steering of a car

Start with nothing plugged in. It then draws the three axes in the terminal:

    python3 bridge.py "motionstage://192.168.1.5:7788?fp=...&code=123456" --follow Car

With the board from buck/buck.ino:

    python3 bridge.py "motionstage://..." --follow Car --knob 0=Car/steer --port /dev/ttyACM0

`send` is the only place that knows what the machine understands. Change it for another controller.
"""
import argparse
import bisect
import collections
import json
import math
import os
import pathlib
import sys
import time

try:
    from motionstage.device import Device
except ImportError:  # straight from the repository
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "python"))
    from motionstage.device import Device
from motionstage.link import CallFailed, LinkClosed

DELAY = 0.08      # seconds behind the scene, so that a packet that is less late than this does not show
WASHOUT = 1.0     # seconds. Bumps go to the machine, but a long climb fades away before it runs out of travel
CUT = 0.1         # metres. A bigger jump than this is a cut in the scene, not a bump
AXIS = {"x": (1, 0, 0), "y": (0, 1, 0), "z": (0, 0, 1), "-x": (-1, 0, 0), "-y": (0, -1, 0), "-z": (0, 0, -1)}


def turn(q, v):
    """Rotate v by the x y z w quaternion q."""
    x, y, z, w = q
    tx, ty, tz = 2 * (y * v[2] - z * v[1]), 2 * (z * v[0] - x * v[2]), 2 * (x * v[1] - y * v[0])
    return (v[0] + w * tx + y * tz - z * ty, v[1] + w * ty + z * tx - x * tz, v[2] + w * tz + x * ty - y * tx)


class Axes:
    """Turns where an object is into pitch (nose up), roll (right side down), both in degrees, and heave in metres."""

    def __init__(self, front, up):
        self.front, self.up = AXIS[front], AXIS[up]
        self.slow = None

    def __call__(self, t, position, rotation):
        f, u = turn(rotation, self.front), turn(rotation, self.up)
        right_y = f[2] * u[0] - f[0] * u[2]
        y, dt = position[1], t - self.t if self.slow else 0
        if not self.slow or abs(y - self.y - self.speed * dt) > CUT:
            self.slow, self.speed = [y, 0.0], 0.0  # start again in the middle
        elif dt > 0:
            self.speed = (y - self.y) / dt
        self.y, self.t = y, t
        k = 1 - math.exp(-max(0, dt) / WASHOUT)
        heave = y
        for i in 0, 1:  # once for where it is, once more for how fast it climbs
            self.slow[i] += (heave - self.slow[i]) * k
            heave -= self.slow[i]
        lean = lambda s: math.degrees(math.asin(max(-1.0, min(1.0, s))))
        return lean(f[1]), lean(-right_y), heave


def between(times, values, t):
    """The values at time t, on a straight line between the two around it."""
    i = bisect.bisect_right(times, t)
    if i == 0 or i == len(times):
        return values[min(i, len(times) - 1)]
    k = (t - times[i - 1]) / (times[i] - times[i - 1])
    return tuple(a + (b - a) * k for a, b in zip(values[i - 1], values[i]))


class Follower:
    """Where the machine should be right now."""

    def __init__(self, link, subject, front, up, lead):
        self.link, self.subject, self.lead = link, subject, lead
        self.new = lambda: Axes(front, up)
        self.axes = self.new()
        self.live = collections.deque(maxlen=64)
        self.takes = {}
        self.handle = link.request("motion.open", {"subject": subject})["handle"]

    def take(self):
        """All of the take on screen, or None. With it the machine does the same move every time, whatever the Wi-Fi does."""
        t = self.link.stage["timeline"]["take"]
        if t and t not in self.takes:
            self.takes[t] = None
            self.link.call("take.get", {"take": t}, lambda r, e: r and self.prepare(t, r))
        return self.takes.get(t)

    def prepare(self, name, take):
        poses = take["subjects"].get(self.subject, {}).get("pose")
        if poses:
            axes = self.new()
            self.takes[name] = take["start"], [axes(i / take["fps"], p[:3], p[3:]) for i, p in enumerate(poses)]

    def now(self):
        for p in self.link.take_poses():
            if p.handle == self.handle and (not self.live or p.t > self.live[-1][0]):
                self.live.append((p.t, self.axes(p.t / 1e6, p.position, p.rotation)))
        take = self.take()
        if take:
            start, track = take
            frame = self.link.frame_now() + self.lead * self.link.stage["timeline"]["fps"]
            return between(range(len(track)), track, frame - start)
        if not self.live:
            return None
        times, values = zip(*self.live)
        return between(times, values, self.link.hub_now() - DELAY * 1e6)


class Knob:
    def __init__(self, link, what):
        """`what` is like Car/steer, with names or ids as they are on the stage."""
        name, _, channel = what.partition("/")
        self.link, self.subject = link, find(link, name)
        channels = link.stage["subjects"][self.subject]["channels"]
        self.channel = next((k for k, c in channels.items() if channel.lower() in (k.lower(), c["label"].lower())), None)
        if self.channel is None:
            raise LookupError("%s has no %s, only: %s" % (name, channel, ", ".join(channels) or "nothing to turn"))
        self.first = self.last = None

    def turned(self, x):
        """x is 0 to 1. Nothing happens until somebody turns it, so plugging it in does not move the scene."""
        if self.first is None:
            self.first = x
        if x == self.last or (self.last is None and abs(x - self.first) < 0.02):
            return
        self.last = x
        c = self.link.stage["subjects"][self.subject]["channels"][self.channel]
        lo, hi = c["min"], c["max"]
        ratio = self.channel in ("focal", "focus", "fstop") and lo > 0  # lenses feel even when every step is a ratio
        value = lo * (hi / lo) ** x if ratio else lo + (hi - lo) * x
        self.link.call("channel.set", {"subject": self.subject, "channel": self.channel, "value": value}, self.answer)

    def answer(self, _, error):
        if error:
            print("\n%s: %s" % (self.channel, error))


class Unplugged(OSError):
    """The board is gone."""


class Board:
    """The Arduino. A line of text each way.

    Opening the port restarts an Uno, and its servos then jump to the middle. So this stays open while the
    hub is away.
    """

    def __init__(self, port):
        import termios
        import tty
        try:
            self.fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
        except OSError as e:
            raise Unplugged("Cannot open %s, %s" % (port, e.strerror)) from None
        try:
            tty.setraw(self.fd)
            a = termios.tcgetattr(self.fd)
            a[2] &= ~termios.HUPCL  # so that an Uno does not restart when we close it either
            a[4] = a[5] = termios.B115200
            termios.tcsetattr(self.fd, termios.TCSANOW, a)
        except termios.error:
            os.close(self.fd)
            raise Unplugged("%s is not a serial port" % port) from None
        self.flush = lambda: termios.tcflush(self.fd, termios.TCIFLUSH)
        self.rest = b""
        self.stopped = False

    def close(self):
        os.close(self.fd)

    def forget(self):
        """Skip what it said while nobody listened, or an old turn of a knob would count as a new one."""
        self.flush()
        self.rest = b""

    def send(self, axes):
        """Each axis is -1 to 1 of its travel."""
        try:
            os.write(self.fd, b"M %d %d %d\n" % tuple(round(a * 1000) for a in axes))
        except BlockingIOError:
            pass  # it is behind, and a newer one follows
        except OSError:
            raise Unplugged("The board is gone") from None

    def read(self):
        try:
            new = os.read(self.fd, 4096)
        except BlockingIOError:
            return
        except OSError:
            new = b""
        if not new:
            raise Unplugged("The board is gone")
        *lines, self.rest = (self.rest + new).split(b"\n")
        for line in lines:
            words = line.split()
            if len(words) == 3 and words[0] == b"K" and words[1].isdigit() and words[2].isdigit():
                yield int(words[1]), min(int(words[2]), 1000) / 1000
            elif len(words) == 2 and words[0] == b"E":
                self.stopped = words[1] == b"1"


class Screen:
    """Stands in for the machine."""

    stopped = False

    def close(self):
        pass

    def forget(self):
        pass

    def send(self, axes):
        bars = "   ".join("%s [%s]" % (n, "".join("|" if i == round((a + 1) * 10) else "-" for i in range(21))) for n, a in zip(("pitch", "roll", "heave"), axes))
        print("\r" + bars, end="", flush=True)

    def read(self):
        return ()


def find(link, name):
    for k, s in link.stage["subjects"].items():
        if name.lower() in (k.lower(), s["name"].lower()):
            return k
    raise LookupError("There is no %s on this stage, only: %s" % (name, ", ".join(s["name"] for s in link.stage["subjects"].values()) or "nothing"))


def connect(url, memory):
    """The code in the link changes. After the first time the hub knows this machine by its token."""
    hub = url.partition("fp=")[2].partition("&")[0]
    try:
        paired = json.loads(memory.read_text())
        known = paired.get(hub, {})
    except (OSError, ValueError, AttributeError):  # not there yet, or damaged. The code in the link still works
        paired, known = {}, {}
    try:
        link = Device(url, "Motion base", device_id=known.get("id"), token=known.get("token"))
    except LinkClosed as e:
        if e.code != "pairing" or not known:
            raise
        link = Device(url, "Motion base", device_id=known["id"])  # somebody made the hub forget us, so use the code
    if link.token:
        paired[hub] = {"id": link.client_id, "token": link.token}
        new = memory.with_name(memory.name + ".new")
        try:
            with open(os.open(new, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
                json.dump(paired, f)
            os.replace(new, memory)
        except OSError as e:
            print("Cannot remember the pairing, so this needs a new link next time. %s" % e)
    return link


def alone(memory):
    """The hub knows this machine by what is in `memory`. Two bridges with the same one throw each other off the stage."""
    import fcntl
    try:
        lock = open(memory.with_name(memory.name + ".lock"), "w")
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit("Another bridge is already running here. Give this one its own --memory")
    except OSError:
        return None
    return lock


def run(link, machine, a):
    subject = a.follow and find(link, a.follow)
    follower = subject and Follower(link, subject, a.front, a.up, a.lead)
    knobs = {int(n): Knob(link, what) for n, _, what in (k.partition("=") for k in a.knob)}
    travel = a.pitch, a.roll, a.heave
    stopped = False
    machine.forget()
    while not link.closed:
        link.poll()
        # It has a new handle when it left and came back, even if that was too quick to see.
        if subject and link.stage["subjects"].get(subject, {}).get("handle") != follower.handle:
            raise LookupError("%s left the stage" % a.follow)
        for n, x in machine.read():
            if n in knobs:
                knobs[n].turned(x)
        if machine.stopped != stopped:
            stopped = machine.stopped
            print("\n" + ("Somebody hit the stop switch" if stopped else "The stop switch is back in"))
        axes = follower and follower.now()
        if axes:
            machine.send([max(-1.0, min(1.0, v / full)) for v, full in zip(axes, travel)])
        time.sleep(0.01)
    raise LinkClosed(link.closed)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("link", help="the pairing link, from the QR code or the DCC")
    ap.add_argument("--port", help="serial port of the board")
    ap.add_argument("--follow", metavar="NAME", help="the object whose motion goes to the machine")
    ap.add_argument("--knob", metavar="0=NAME/VALUE", action="append", default=[], help="what a knob turns. Once per knob")
    ap.add_argument("--front", choices=AXIS, default="-y", help="the axis that points out of the nose of the object, such as --front=-z (default -y, as in Blender)")
    ap.add_argument("--up", choices=AXIS, default="z", help="the axis that points out of its roof (default z, as in Blender)")
    ap.add_argument("--pitch", type=float, default=15, help="degrees at the end of the travel")
    ap.add_argument("--roll", type=float, default=15, help="degrees at the end of the travel")
    ap.add_argument("--heave", type=float, default=0.1, help="metres at the end of the travel")
    ap.add_argument("--lead", type=float, default=0.0, help="seconds the machine lags behind. A take is sent that much earlier")
    ap.add_argument("--memory", type=pathlib.Path, default=pathlib.Path.home() / ".motionstage-bridge.json", help="where the pairing is kept")
    a = ap.parse_args()
    lock = alone(a.memory)  # noqa: F841, held until we exit
    machine = None
    while True:
        link = None
        try:
            machine = machine or (Board(a.port) if a.port else Screen())
            link = connect(a.link, a.memory)
            print("On stage with %s" % (link.stage["name"] or "the hub"), flush=True)
            run(link, machine, a)
        except CallFailed as e:
            sys.exit("This hub is too old to tell a machine how things move" if e.code == "unknown" else str(e))
        except (LinkClosed, LookupError, OSError) as e:
            if getattr(e, "code", "") in ("pairing", "fingerprint", "version"):
                sys.exit(str(e))
            print("\n%s. Trying again." % str(e).rstrip("."), flush=True)
            if machine and isinstance(e, Unplugged):
                machine.close()
                machine = None
        finally:
            if link:
                link.close()
        time.sleep(1)  # nobody talks to the board meanwhile, so it goes back to the middle


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        print()
