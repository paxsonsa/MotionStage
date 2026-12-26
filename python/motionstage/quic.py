# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""The device side of a hub connection: QUIC on one UDP port.

    control    one bidirectional stream, framed like the host's TCP connection
    poses      datagrams
    pictures   one stream each, put back in order by `FrameOrder`
"""
import asyncio
import hashlib
import json
import ssl
import threading

try:
    from aioquic.asyncio import QuicConnectionProtocol
    from aioquic.asyncio.client import connect
    from aioquic.quic import events
    from aioquic.quic.configuration import QuicConfiguration
    from cryptography.hazmat.primitives.serialization import Encoding
except ImportError as e:
    raise ImportError('A Python device needs QUIC and Python 3.10 or newer: pip install "aioquic>=1.9.1"') from e

from .link import _HEAD, _PIXELS, JSON, POSE, VIDEO, Link, LinkClosed, Video, frame


class FrameOrder:
    """Pictures travel separately, so a small one can overtake a big one.

    Each builds on the one before it, except keyframes, which stand alone and make
    everything older pointless. The hub always follows a gap it made with a keyframe.
    """

    def __init__(self):
        self.next = None
        self.held = {}

    def add(self, seq, v):
        """Returns the pictures that can be decoded now."""
        if v.key and (self.next is None or seq >= self.next):
            self.held = {k: h for k, h in self.held.items() if k > seq}
            self.next = seq
        if self.next is None or seq > self.next:
            self.held[seq] = v
            return []
        if seq < self.next:
            return []
        ready = [v]
        self.next += 1
        while self.next in self.held:
            ready.append(self.held.pop(self.next))
            self.next += 1
        return ready


class _Protocol(QuicConnectionProtocol):
    link = None

    def quic_event_received(self, event):
        if self.link:
            self.link._event(event)


class QuicLink(Link):
    def __init__(self, address, port, hello, fingerprint, timeout=5.0):
        """Connect, check that it is the hub with this certificate, then say hello."""
        super().__init__()
        self._fingerprint = fingerprint.lower()
        self._hello = dict(hello, t="hello", msp=3)
        self._control = bytearray()
        self._streams = {}
        self._order = {}
        self._ready = threading.Event()
        self._refusal = None
        self._loop = asyncio.new_event_loop()
        self._stop = asyncio.Event()
        self._thread = threading.Thread(target=self._run, args=(address, port), name="motionstage-quic", daemon=True)
        self._thread.start()
        if not self._ready.wait(timeout):
            self._shut("The hub did not answer")
        if self._refusal or not self.stage:
            self._thread.join(2)
            raise self._refusal or LinkClosed(self._closed or "The hub did not answer")

    # -- the network thread --------------------------------------------------

    def _run(self, address, port):
        try:
            self._loop.run_until_complete(self._session(address, port))
        except Exception as e:  # whatever went wrong, the owner has to hear about it
            self._end(str(e) or type(e).__name__)
        finally:
            self._loop.close()
            self._ready.set()

    async def _session(self, address, port):
        cfg = QuicConfiguration(is_client=True, alpn_protocols=["msp/3"], verify_mode=ssl.CERT_NONE, idle_timeout=5.0,
                                max_datagram_frame_size=65536, max_data=1 << 24, max_stream_data=1 << 23)
        # Self-signed, so no authority can vouch for it. The fingerprint below is the check.
        async with connect(address, port, configuration=cfg, create_protocol=_Protocol) as p:
            found = hashlib.sha256(p._quic.tls._peer_certificate.public_bytes(Encoding.DER)).hexdigest()
            if found != self._fingerprint:
                self._refusal = LinkClosed("This is not the hub that was paired", "fingerprint")
                return
            self._protocol, p.link = p, self
            self._stream = p._quic.get_next_available_stream_id()
            self._transmit(JSON, json.dumps(self._hello).encode())
            while not self._stop.is_set():
                try:
                    await asyncio.wait_for(self._stop.wait(), 1.0)
                except asyncio.TimeoutError:
                    self._ping()

    def _event(self, e):
        if isinstance(e, events.DatagramFrameReceived):
            if e.data[:1] == bytes([POSE]):
                self._receive(POSE, e.data[1:])
        elif isinstance(e, events.StreamDataReceived):
            if e.stream_id == self._stream:
                self._control += e.data
                self._read_control()
                if e.end_stream:
                    self._end("The hub closed the connection")
                return
            self._streams.setdefault(e.stream_id, bytearray()).extend(e.data)
            if e.end_stream:
                self._picture(bytes(self._streams.pop(e.stream_id)))
        elif isinstance(e, events.StreamReset):
            self._streams.pop(e.stream_id, None)  # too late to be useful
        elif isinstance(e, events.ConnectionTerminated):
            self._end(e.reason_phrase or "The hub closed the connection")

    def _read_control(self):
        while len(self._control) >= _HEAD.size:
            n, kind = _HEAD.unpack_from(self._control)
            if len(self._control) < 4 + n:
                return
            body = bytes(self._control[5:4 + n])
            del self._control[:4 + n]
            if self.stage:
                self._receive(kind, body)
            elif kind == JSON:
                m = json.loads(body)
                if m.get("t") == "waiting":
                    continue  # somebody has to say yes first
                try:
                    self._welcomed(m)
                    self._ready.set()
                except LinkClosed as e:
                    self._refusal = e
                    self._end(str(e))

    def _picture(self, b):
        if b[0] != VIDEO or not self.on_video:
            return
        handle, _codec, flags, w, h, t = _PIXELS.unpack_from(b, 5)
        v = Video(handle, bool(flags & 1), w, h, t, b[5 + _PIXELS.size:])
        for ready in self._order.setdefault(handle, FrameOrder()).add(int.from_bytes(b[1:5], "big"), v):
            self.on_video(ready)

    def _transmit(self, kind, body):
        if self._stop.is_set():
            return
        q = self._protocol._quic
        if kind == POSE:
            q.send_datagram_frame(bytes([POSE]) + body)
        else:
            q.send_stream_data(self._stream, frame(kind, body))
        self._protocol.transmit()

    def _end(self, why):
        if self._closed is None:
            self._closed = why
        self._stop.set()

    # -- any thread ----------------------------------------------------------

    def _on_loop(self, f, *args):
        try:
            self._loop.call_soon_threadsafe(f, *args)
        except RuntimeError:
            pass  # the loop has ended, so has the connection

    def _send(self, kind, body):
        self._on_loop(self._transmit, kind, body)

    def _shut(self, why):
        self._on_loop(self._end, why)
        if self._closed is None:
            self._closed = why or "closed"
