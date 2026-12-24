"""What the browser does for the hub page, without a browser."""
import base64
import hashlib
import json
import os
import socket
import struct
import threading
import urllib.error
import urllib.request

from motionstage.link import JSON, VIDEO, Link, LinkClosed


class Desk(Link):
    def __init__(self, page, key=None, origin=None, host=None):
        super().__init__()
        self.base, self.key = page.split("/#")
        self.key = key or self.key
        self.desk, self.bye, self.videos = {}, None, []
        at = self.base.split("//")[1]
        name, port = at.split(":")
        self._sock = socket.create_connection((name, int(port)), timeout=5)
        nonce = base64.b64encode(os.urandom(16)).decode()
        self._sock.sendall(("GET /link HTTP/1.1\r\nHost: %s\r\nOrigin: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                            "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: %s\r\n\r\n" % (host or at, origin or self.base, nonce)).encode())
        self._file = self._sock.makefile("rb")
        status = self._file.readline().decode()
        head = {}
        for line in iter(self._file.readline, b"\r\n"):
            if not line:
                break
            k, v = line.decode().split(":", 1)
            head[k.lower()] = v.strip()
        if " 101 " not in status:
            raise LinkClosed(status.strip(), status.split()[1])
        want = hashlib.sha1((nonce + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
        assert head["sec-websocket-accept"] == base64.b64encode(want).decode()
        self._sock.sendall(b"\x8a\x80\0\0\0\0")  # browsers answer the first ping whenever they like, even before this
        self._send(JSON, json.dumps({"t": "hello", "msp": 3, "role": "desk", "key": self.key}).encode())
        self._welcomed(json.loads(self._message()[1]))
        threading.Thread(target=self._run, daemon=True).start()

    def _send(self, kind, body):
        assert kind == JSON
        mask = os.urandom(4)
        n = len(body)
        head = struct.pack(">BB", 0x81, 0x80 | n) if n < 126 else struct.pack(">BBH", 0x81, 0xFE, n)
        self._sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(body)))

    def _message(self):
        while True:
            a, n = self._file.read(2)
            n = {126: lambda: struct.unpack(">H", self._file.read(2))[0], 127: lambda: struct.unpack(">Q", self._file.read(8))[0]}.get(n, lambda: n)()
            body = self._file.read(n)
            if a & 15 == 9:
                self._sock.sendall(b"\x8a\x80\0\0\0\0")
            elif a & 15 == 8:
                raise LinkClosed("closed")
            else:
                return a & 15, body

    def _run(self):
        try:
            while True:
                op, body = self._message()
                if op == 2 and body[0] == VIDEO:
                    self.videos.append(body)
                elif op == 2:
                    self._receive(body[0], body[1:])
                else:
                    m = json.loads(body)
                    if m["t"] == "desk":
                        self.desk = m
                    elif m["t"] == "bye":
                        self.bye = m
                    else:
                        self._receive(JSON, body)
        except (OSError, ValueError, LinkClosed) as e:
            self._closed = self._closed or str(e) or "closed"

    def _shut(self, why):
        self._closed = self._closed or why
        self._sock.close()

    def get(self, path, key=None, **headers):
        """(status, headers, body)"""
        q = urllib.request.Request(self.base + path, headers=dict(headers, Authorization="Bearer " + (key or self.key)))
        try:
            with urllib.request.urlopen(q, timeout=5) as r:
                return r.status, r.headers, r.read()
        except urllib.error.HTTPError as e:
            return e.code, e.headers, e.read()
