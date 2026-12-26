"""examples/hardware: the real sketch, built for this computer, on a virtual serial port."""
import importlib.util
import math
import os
import re
import shutil
import subprocess
import sys
import threading
import time

import pytest

from conftest import ROOT
from motionstage.space import from_z_up
from test_session import operate

HARDWARE = ROOT / "examples/hardware"
spec = importlib.util.spec_from_file_location("bridge", HARDWARE / "bridge.py")
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)

CAR = {"name": "Car", "kind": "object", "channels": {"steer": {"label": "Steering", "value": 0, "min": -1, "max": 1, "unit": ""}}}
PITCH, ROLL, HEAVE = 9, 10, 11


def nose_up(degrees):
    a = math.radians(degrees) / 2
    return math.sin(a), 0.0, 0.0, math.cos(a)


@pytest.fixture(scope="module")
def sketch(tmp_path_factory):
    cc = shutil.which("c++")
    if os.name == "nt" or not cc:
        pytest.skip("needs a C++ compiler and a system with virtual serial ports")
    exe = tmp_path_factory.mktemp("sketch") / "buck"
    here = ROOT / "python/tests/arduino"
    subprocess.run([cc, "-std=c++17", "-Wall", "-Wextra", "-Werror", "-pthread", "-I", here, "-include", "Arduino.h", "-x", "c++",
                    HARDWARE / "buck/buck.ino", "-o", exe], check=True)
    return exe


class Rig:
    """The sketch and the bridge, with somebody watching the servos."""

    def __init__(self, s, sketch, *more, follow=True):
        import pty
        import tty
        ours, theirs = pty.openpty()
        tty.setraw(theirs)
        os.set_blocking(ours, False)
        self.pulse, self.history, self.said = {}, [], ""
        self.board = subprocess.Popen([sketch, str(ours), *more], pass_fds=[ours], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        s.host.put("car", CAR)
        self.bridge = subprocess.Popen(
            [sys.executable, "-u", HARDWARE / "bridge.py", s.url, "--port", os.ttyname(theirs), "--knob", "0=Car/Steering",
             "--front=-z", "--up", "y", "--memory", s.tmp / "bridge.json", *(("--follow", "Car") if follow else ())], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.fds = ours, theirs
        for f in self.watch, self.listen:
            threading.Thread(target=f, daemon=True).start()
        s.until(lambda: s.host.stage["motion"].get("car") if follow else "On stage" in self.said, timeout=8)

    def watch(self):
        for line in self.board.stdout:
            pin, us = map(int, line.split())
            self.pulse[pin] = us
            self.history.append((time.monotonic(), pin, us))

    def listen(self):
        for line in self.bridge.stdout:
            self.said += line

    def pin(self, text):
        self.board.stdin.write(text + "\n")
        self.board.stdin.flush()

    def close(self):
        for p in self.bridge, self.board:
            p.kill()
            p.wait()
        for fd in self.fds:
            os.close(fd)
        self.fds = ()


@pytest.fixture
def rig(s, sketch):
    r = Rig(s, sketch)
    yield r
    r.close()


def test_the_scene_moves_the_board_and_a_knob_moves_the_scene(s, rig):
    seq = [0]

    def car(pitch=0.0, y=0.0):
        seq[0] += 1
        s.host.send_pose(s.host.handles["car"], seq[0], 0, (0, y, 0), nose_up(pitch))
        time.sleep(0.004)

    steer = lambda: s.host.stage["subjects"]["car"]["channels"]["steer"]["value"]
    s.until(lambda: rig.pulse.get(PITCH) == 1500, every=car)
    # Half of the travel, because 7.5 is half of 15 degrees. It eases in first and never jumps.
    s.until(lambda: abs(rig.pulse[PITCH] - 1650) <= 2, timeout=6, every=lambda: car(7.5))
    assert rig.pulse[ROLL] == rig.pulse[HEAVE] == 1500
    moves = [us for _, pin, us in rig.history if pin == PITCH]
    assert all(abs(b - a) <= 5 for a, b in zip(moves, moves[1:])), moves
    # The board says where its knobs are once a second. That alone changes nothing, but turning one does.
    s.until(lambda: time.monotonic() - rig.history[0][0] > 1.3, every=lambda: car(7.5))
    assert steer() == 0
    rig.pin("A 0 1023")
    s.until(lambda: steer() == 1, every=lambda: car(7.5))
    rig.pin("A 0 256")
    s.until(lambda: abs(steer() + 0.5) < 0.01, every=lambda: car(7.5))
    # The stop switch opens: it stays where it is, whatever the scene does.
    rig.pin("D 2 1")
    s.until(lambda: "stop switch" in rig.said, every=lambda: car(7.5))
    held = rig.pulse[PITCH]
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > 0.6, every=lambda: car(-15))
    assert rig.pulse[PITCH] == held
    # Closed again, it eases in slowly.
    rig.pin("D 2 0")
    t0, rig.history[:] = time.monotonic(), []
    s.until(lambda: rig.pulse[PITCH] < held - 40, every=lambda: car(-15))
    assert all(abs(b[2] - a[2]) <= 2 for a, b in zip(rig.history, rig.history[1:]) if a[1] == b[1] == PITCH)
    # The computer dies: back to the middle by itself, also slowly.
    rig.bridge.kill()
    s.until(lambda: rig.pulse[PITCH] == 1500, timeout=9)


def test_an_old_turn_of_a_knob_does_nothing_and_the_port_stays_open(s, rig):
    steer = lambda: s.host.stage["subjects"].get("car", CAR)["channels"]["steer"]["value"]
    s.until(lambda: rig.pulse.get(PITCH) == 1500)
    s.until(lambda: time.monotonic() - rig.history[0][0] > 1.3)
    s.host.drop("car")
    s.until(lambda: "left the stage" in rig.said)
    rig.pin("A 0 1023")  # while the bridge is away
    time.sleep(0.3)
    s.host.put("car", CAR)
    s.until(lambda: s.host.stage["motion"].get("car"), timeout=5)
    t0 = time.monotonic()
    s.until(lambda: time.monotonic() - t0 > 1.4)
    assert steer() == 0
    rig.pin("A 0 0")
    s.until(lambda: steer() == -1)
    # Gone and back too quickly to see: it follows the new one.
    s.host.drop("car")
    s.host.put("car", CAR)
    s.until(lambda: not s.host.stage["motion"])
    s.until(lambda: s.host.stage["motion"].get("car"), timeout=5)
    assert "board" not in rig.said and "Cannot open" not in rig.said


def test_the_board_waits_for_the_stop_switch_before_its_first_move(s, sketch):
    rig = Rig(s, sketch, "2")
    try:
        t0 = time.monotonic()
        s.until(lambda: time.monotonic() - t0 > 0.5)
        assert not rig.pulse
        rig.pin("D 2 0")
        s.until(lambda: rig.pulse.get(PITCH) == 1500)
    finally:
        rig.close()


def test_a_bridge_with_only_a_knob_notices_an_unplugged_board(s, sketch):
    rig = Rig(s, sketch, follow=False)
    try:
        rig.board.kill()
        rig.board.wait()
        for fd in rig.fds:
            os.close(fd)
        rig.fds = ()
        s.until(lambda: "The board is gone. Trying again" in rig.said and "Cannot open" in rig.said, timeout=5)
    finally:
        rig.close()


def test_a_damaged_memory_and_a_second_bridge(s):
    if os.name == "nt":
        pytest.skip("the bridge does not run on Windows")
    memory = s.tmp / "bridge.json"
    memory.write_text("{")
    s.host.put("car", CAR)
    run = lambda: subprocess.Popen([sys.executable, "-u", HARDWARE / "bridge.py", s.url, "--follow", "Car", "--memory", memory],
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    first = run()
    try:
        s.until(lambda: s.host.stage["motion"].get("car"), timeout=8)
        assert memory.stat().st_mode & 0o777 == 0o600 and "token" in memory.read_text()
        second = run()
        assert "Another bridge is already running" in second.communicate(timeout=8)[0] and second.returncode == 1
    finally:
        first.kill()
        first.wait()


def test_a_take_is_the_same_move_every_time(s):
    s.host.put("car", CAR)
    phone, machine = s.device("Phone"), s.device("Buck")
    s.until(lambda: "car" in machine.stage["subjects"])
    operate(s, phone, "car")
    phone.request("take.record")
    t0 = time.monotonic()

    def drive():
        t = time.monotonic() - t0
        phone.pose((0, 1.5 + 0.02 * math.sin(9 * t), 0), nose_up(8 * math.sin(4 * t)))
        time.sleep(0.004)

    s.until(lambda: time.monotonic() - t0 > 1.5, every=drive)
    take = phone.request("take.cut")["id"]
    f = bridge.Follower(machine, "car", "-z", "y", 0)
    phone.request("rig.release")
    passes = []
    for _ in range(2):
        phone.request("take.play", {"take": take})
        s.until(lambda: machine.stage["timeline"]["take"] == take and (f.now(), f.takes.get(take))[1])
        seen = {}

        def look():
            seen[round(machine.frame_now() * 8)] = f.now()  # eight times as fine as the frames

        s.until(lambda: machine.frame_now() > 30, every=look)
        passes.append(seen)
        phone.request("take.close")
        s.until(lambda: not machine.stage["timeline"]["take"])
    both = passes[0].keys() & passes[1].keys()
    assert len(both) > 60
    assert max(abs(a - b) for k in both for a, b in zip(passes[0][k], passes[1][k])) < 0.3
    assert max(v[0] for v in passes[0].values()) > 6


def test_a_long_climb_fades_and_bumps_do_not():
    axes = bridge.Axes("-z", "y")
    out = [axes(i / 60, (0, 0.6 * i / 60 + 0.05 * math.sin(7 * i / 60), 0), (0, 0, 0, 1))[2] for i in range(60 * 12)]
    assert max(map(abs, out[-120:])) < 0.06 and max(out[-120:]) > 0.045


@pytest.mark.parametrize("fps", [24, 60])
@pytest.mark.parametrize("jump", [0.3, 1.0, 3.0])
def test_a_cut_does_not_throw_the_machine(fps, jump):
    """The end of a loop, or a seek. The object is somewhere else at once."""
    axes = bridge.Axes("-z", "y")
    out = [axes(i / fps, (0, jump * (i // (2 * fps) % 2), 0), (0, 0, 0, 1))[2] for i in range(8 * fps)]
    assert max(map(abs, out)) < 0.001


def test_axes_know_which_way_is_front():
    # The same car, nose up by 10 degrees and then leaning right, in a DCC with Y up and in Blender.
    a = math.radians(10) / 2
    assert bridge.Axes("-z", "y")(0, (0, 0, 0), nose_up(10))[0] == pytest.approx(10)
    assert bridge.Axes("-z", "y")(0, (0, 0, 0), (0, 0, -math.sin(a), math.cos(a)))[1] == pytest.approx(10)
    for turned, want in (((-math.sin(a), 0, 0, math.cos(a)), (10, 0)), ((0, -math.sin(a), 0, math.cos(a)), (0, 10))):
        _, q = from_z_up((0, 0, 0), turned)
        assert bridge.Axes("-y", "z")(0, (0, 0, 0), q)[:2] == pytest.approx(want, abs=1e-6)
