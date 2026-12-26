"""The examples and the code in the README, run the way somebody would who has just cloned the repository."""
import json
import os
import re
import socket
import struct
import subprocess
import sys
import threading
import time

from conftest import HUB, ROOT
from motionstage import Device


def frame(kind, body):
    return struct.pack(">IB", len(body) + 1, kind) + body


def local(url):
    head, tail = url.split("?")
    return "motionstage://127.0.0.1:%s?%s" % (head.rpartition(":")[2], tail)


class Example:
    """A host from examples/, and what it prints."""

    def __init__(self, tmp, name):
        self.lines = []
        env = dict(os.environ, MOTIONSTAGE_HUB=str(HUB), MOTIONSTAGE_DATA=str(tmp / "data"))
        self.process = subprocess.Popen([sys.executable, "-u", ROOT / "examples" / name], stdout=subprocess.PIPE,
                                        stderr=subprocess.STDOUT, text=True, env=env)
        threading.Thread(target=lambda: self.lines.extend(iter(self.process.stdout.readline, "")), daemon=True).start()

    def until(self, check, every=lambda: None, timeout=8):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            every()
            r = check()
            if r:
                return r
            time.sleep(0.01)
        raise AssertionError("timed out: " + "".join(self.lines))

    def url(self):
        return local(self.until(lambda: re.findall(r"motionstage://\S+", "".join(self.lines)))[0])

    def close(self):
        self.process.terminate()  # its hub notices and stops by itself
        self.process.wait()


def test_a_host_needs_only_a_socket_and_json(tmp_path):
    x = Example(tmp_path, "bare_host.py")
    try:
        d = Device(x.url(), "Knob")
        assert d.request("motion.open", {"subject": "lamp"})
        d.request("channel.set", {"subject": "lamp", "channel": "power", "value": 75})
        x.until(lambda: "subjects/lamp/channels/power/value 75" in "".join(x.lines))
        where = []
        t0 = time.monotonic()
        x.until(lambda: time.monotonic() - t0 > 6, every=lambda: (d.poll(), where.extend(p.position[0] for p in d.take_poses())), timeout=9)
        assert not d.closed and x.process.poll() is None  # the device outlives its 5 quiet seconds
        assert min(where) < -0.3 and max(where) > 0.3
        d.close()
    finally:
        x.close()


def test_a_refused_host_hears_why(s):
    """Even if it did not wait for the answer and went on talking."""
    with socket.create_connection(("127.0.0.1", s.hub.info["host_port"])) as c:
        c.sendall(frame(1, json.dumps({"t": "hello", "msp": 3, "role": "host", "id": "x", "key": s.hub.info["key"]}).encode()))
        c.sendall(frame(1, b'{"t":"ping","at":1}') * 50)
        time.sleep(0.2)
        got = b""
        while True:
            more = c.recv(4096)
            if not more:
                break
            got += more
            c.shutdown(socket.SHUT_WR) if b"}" in more else None
    assert json.loads(got[5:])["code"] == "bad_request" and b"8 to 64" in got


def test_the_code_in_the_readme(tmp_path, monkeypatch, capsys):
    """Both halves of it, talking to each other."""
    host, device = re.findall(r"```python\n(.*?)```", (ROOT / "README.md").read_text(encoding="utf-8"), re.S)
    monkeypatch.setenv("MOTIONSTAGE_HUB", str(HUB))
    names = {}

    def fill_in(code, what, with_):
        assert what in code
        return code.replace(what, with_)

    def run():
        exec(fill_in(host, "/somewhere/that/stays", (tmp_path / "data").as_posix()), names)

    t = threading.Thread(target=run, daemon=True)
    t.start()

    def until(check):
        end = time.monotonic() + 8
        while time.monotonic() < end:
            if check():
                return
            time.sleep(0.01)
        raise AssertionError("timed out")

    said = []
    until(lambda: said.append(capsys.readouterr().out) or "motionstage://" in "".join(said))
    url = local(re.findall(r"motionstage://\S+", "".join(said))[0])
    mine = {}
    exec(re.sub(r"motionstage://[^\"]+", lambda _: url, device), mine)
    until(lambda: names["host"].stage["subjects"]["lamp"]["channels"]["power"]["value"] == 75)
    d = mine["stage"]
    d.request("rig.grab", {"subject": "lamp"})
    d.request("rig.engage", {"on": True})
    for i in range(20):
        d.pose((i / 10, 0, 0))
        time.sleep(0.01)
    until(lambda: said.append(capsys.readouterr().out) or "Somebody moved the lamp to" in "".join(said))
    d.close()
    names["host"].close()
    t.join(5)
    names["hub"].stop()
