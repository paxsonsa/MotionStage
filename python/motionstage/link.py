# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""One connection to a hub.

Background threads do the socket work. Everything they receive waits in a queue
until you call `poll()`, so state changes and callbacks happen on your thread,
which in a DCC has to be the main one. Poses skip the queue: only the newest one
per subject is kept.

`Link` is the part every connection shares. `TcpLink` is for hosts on the hub's
own machine. Devices use QUIC, see quic.py.
"""
import collections
import json
import socket
import struct
import threading
import time

JSON, POSE, VIDEO, PIXELS = 1, 2, 3, 4
_HEAD = struct.Struct(">IB")
_POSE = struct.Struct(">HHIQ7f")
_PIXELS = struct.Struct(">HBBHHQ")  # also the video header

Pose = collections.namedtuple("Pose", "handle seq t position rotation")
Video = collections.namedtuple("Video", "handle key width height t data")


class LinkClosed(ConnectionError):
    """The hub refused or dropped the connection. `code` says why, if known."""

    def __init__(self, message, code="closed"):
        super().__init__(message)
        self.code = code


class CallFailed(RuntimeError):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def _now():
    # time.monotonic would do, but before Python 3.13 it only moves every 16 ms on Windows.
    return time.perf_counter_ns() // 1000


class Link:
    """Subclasses move frames: `_send(kind, body)` out, `_receive(kind, body)` in."""

    def __init__(self):
        self._in = collections.deque()
        self._poses = {}
        self._replies = {}
        self._next_call = 1
        self._closed = None
        self._best_rtt = None
        self._offset = 0
        self.on_patch = None   # f(ops)
        self.on_call = None    # f(method, params, client_id) -> result
        self.on_video = None   # f(Video), called on the network thread
        self.stage = {}

    def _welcomed(self, m):
        """Take in the answer to hello, or raise if it was a no."""
        if m.get("t") != "welcome":
            raise LinkClosed(m.get("message", "Unexpected answer"), m.get("code", "closed"))
        self.welcome = m
        self.client_id = m["client"]
        self.stage = m["stage"]
        self._offset = m["now"] - _now()

    # -- state ---------------------------------------------------------------

    @property
    def closed(self):
        """None while connected, otherwise the reason."""
        return self._closed

    def hub_now(self):
        """The hub clock, in microseconds."""
        return _now() + self._offset

    def frame_now(self):
        """The current timeline frame, fractional while running."""
        t = self.stage["timeline"]
        if t["state"] == "stopped":
            return t["frame"]
        return t["frame"] + max(0, self.hub_now() - t["at"]) / 1e6 * t["fps"]

    # -- talking -------------------------------------------------------------

    def call(self, method, params=None, done=None):
        """Call without waiting. `done(result, error)` runs inside a later `poll()`."""
        n = self._next_call
        self._next_call += 1
        if done:
            self._replies[n] = done
        self._json({"t": "call", "id": n, "m": method, "p": params or {}})
        return n

    def notify(self, method, params=None):
        """Call without wanting an answer. For dials and sticks."""
        self._json({"t": "call", "m": method, "p": params or {}})

    def request(self, method, params=None, timeout=5.0):
        """Call and wait. Keeps polling, so callbacks may run meanwhile."""
        box = []
        self.call(method, params, lambda r, e: box.append((r, e)))
        end = time.monotonic() + timeout
        while not box:
            if self._closed:
                raise LinkClosed(self._closed)
            if time.monotonic() > end:
                raise TimeoutError("%s did not answer" % method)
            if not self.poll():
                time.sleep(0.001)
        if box[0][1]:
            raise box[0][1]
        return box[0][0]

    def send_pose(self, handle, seq, t, position, rotation):
        self._send(POSE, _POSE.pack(handle, 0, seq & 0xFFFFFFFF, int(t), *position, *rotation))

    def poll(self, limit=500):
        """Apply everything that arrived. Returns the number of messages handled."""
        n = 0
        while self._in and n < limit:
            m = self._in.popleft()
            n += 1
            t = m.get("t")
            if t == "patch":
                self._apply(m["ops"])
                if self.on_patch:
                    self.on_patch(m["ops"])
            elif t == "ret":
                done = self._replies.pop(m["id"], None)
                if done:
                    ok = m.get("ok")
                    done(m.get("r") if ok else None, None if ok else CallFailed(m.get("code"), m.get("message")))
            elif t == "call":
                self._answer(m)
        return n

    def take_poses(self):
        """The newest pose of every subject that moved since last time."""
        if not self._poses:
            return []
        fresh, self._poses = self._poses, {}
        return list(fresh.values())

    def close(self):
        self._shut("closed")

    # -- internals -----------------------------------------------------------

    def _answer(self, m):
        reply = {"t": "ret", "id": m.get("id")}
        try:
            if self.on_call is None:
                raise CallFailed("unknown", "This host answers no calls")
            reply.update(ok=True, r=self.on_call(m["m"], m.get("p") or {}, m.get("from")) or {})
        except CallFailed as e:
            reply.update(ok=False, code=e.code, message=str(e))
        except Exception as e:  # a broken handler must not take the session down
            reply.update(ok=False, code="host_error", message="%s: %s" % (type(e).__name__, e))
        if m.get("id") is not None:
            self._json(reply)

    def _apply(self, ops):
        for op in ops:
            at = self.stage
            for key in op[0][:-1]:
                at = at[key]
            if len(op) == 2:
                at[op[0][-1]] = op[1]
            else:
                at.pop(op[0][-1], None)

    def _json(self, m):
        self._send(JSON, json.dumps(m, separators=(",", ":")).encode())

    def _ping(self):
        self._json({"t": "ping", "at": _now()})

    def _receive(self, kind, body):
        if kind == POSE:
            v = _POSE.unpack(body)
            self._poses[v[0]] = Pose(v[0], v[2], v[3], v[4:7], v[7:11])
        elif kind == JSON:
            m = json.loads(body)
            if m.get("t") == "pong":
                self._pong(m)
            else:
                self._in.append(m)

    def _pong(self, m):
        now = _now()
        rtt = now - m["at"]
        # Trust quick round trips. Let old records age so a drifting clock is followed.
        if self._best_rtt is None or rtt <= self._best_rtt * 1.2 + 50:
            self._offset = m["now"] - (m["at"] + now) // 2
            self._best_rtt = rtt
        else:
            self._best_rtt *= 1.05

    def _shut(self, why):
        raise NotImplementedError


class TcpLink(Link):
    """Plain TCP to a hub on this machine. It can send pixels."""

    def __init__(self, address, port, hello, timeout=5.0):
        super().__init__()
        self._sock = sock = socket.create_connection((address, port), timeout=timeout)
        sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self._out = collections.deque()
        self._pixels = None
        self._sending_pixels = False
        self._wake = threading.Condition()
        self._write(frame(JSON, json.dumps(dict(hello, t="hello", msp=3)).encode()))
        try:
            kind, body = self._read()
            self._welcomed(json.loads(body) if kind == JSON else {})
        except LinkClosed:
            sock.close()
            raise
        except OSError as e:
            raise LinkClosed("The hub did not answer: %s" % e) from e
        sock.settimeout(12.0)
        for f in (self._reader, self._writer):
            threading.Thread(target=f, name="motionstage-" + f.__name__.strip("_"), daemon=True).start()

    @property
    def can_send_pixels(self):
        return self._pixels is None and not self._sending_pixels and not self._closed

    def send_pixels(self, handle, width, height, data, t=0, bgra=False, bottom_up=False):
        """Queue one raw frame. Do not reuse `data` until `can_send_pixels` is true again."""
        view = memoryview(data).cast("B") if not isinstance(data, memoryview) else data
        if view.nbytes != width * height * 4:
            raise ValueError("%d x %d pixels are %d bytes, not %d" % (width, height, width * height * 4, view.nbytes))
        head = _PIXELS.pack(handle, 1 if bgra else 0, 1 if bottom_up else 0, width, height, int(t))
        with self._wake:
            self._pixels = (_HEAD.pack(1 + len(head) + width * height * 4, PIXELS) + head, view)
            self._wake.notify()

    def _send(self, kind, body):
        with self._wake:
            self._out.append(frame(kind, body))
            self._wake.notify()

    def _write(self, *parts):
        for p in parts:
            self._sock.sendall(p)

    def _writer(self):
        last_ping = 0.0
        try:
            while not self._closed:
                with self._wake:
                    if not self._out and self._pixels is None:
                        self._wake.wait(0.5)
                    small = b"".join(self._out)
                    self._out.clear()
                    pixels, self._pixels = self._pixels, None
                    self._sending_pixels = pixels is not None
                if small:
                    self._write(small)
                if pixels:
                    self._write(*pixels)
                    self._sending_pixels = False
                if time.monotonic() - last_ping > 1.0:
                    last_ping = time.monotonic()
                    self._ping()
        except (OSError, ValueError) as e:
            self._shut(str(e))

    def _read_exact(self, n):
        buf = bytearray(n)
        view = memoryview(buf)
        got = 0
        while got < n:
            k = self._sock.recv_into(view[got:])
            if k == 0:
                raise LinkClosed("The hub closed the connection")
            got += k
        return buf

    def _read(self):
        n, kind = _HEAD.unpack(self._read_exact(5))
        return kind, self._read_exact(n - 1)

    def _reader(self):
        try:
            while not self._closed:
                self._receive(*self._read())
        except (OSError, ValueError) as e:
            self._shut(str(e))

    def _shut(self, why):
        if self._closed is None:
            self._closed = why or "closed"
        try:
            self._sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        try:
            self._sock.close()
        except OSError:
            pass
        with self._wake:
            self._wake.notify_all()


def frame(kind, body):
    return _HEAD.pack(len(body) + 1, kind) + body
