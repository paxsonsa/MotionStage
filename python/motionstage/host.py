# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""Everything a DCC needs: start a hub, publish subjects, receive motion."""
import json
import os
import pathlib
import queue
import subprocess
import sys
import tempfile
import threading
import time
import uuid

from .link import LinkClosed, TcpLink


def find_hub():
    """The hub that came with this package. MOTIONSTAGE_HUB points to another one."""
    exe = "motionstage.exe" if sys.platform == "win32" else "motionstage"
    hub = pathlib.Path(os.environ.get("MOTIONSTAGE_HUB") or pathlib.Path(__file__).parent / "bin" / exe)
    if not hub.is_file():
        raise RuntimeError("There is no MotionStage hub at %s. Set MOTIONSTAGE_HUB to yours" % hub)
    return hub


class HubProcess:
    """A hub that lives exactly as long as we do.

    The hub watches its standard input, so it saves the running take and exits
    even if the DCC crashes.
    """

    def __init__(self, binary=None, name=None, data_dir=None, port=None, open_to_all=False, log=None, extra=()):
        cmd = [str(binary or find_hub()), "--child", "--utc-offset", str(time.localtime().tm_gmtoff)]
        for flag, v in (("--name", name), ("--data-dir", data_dir), ("--port", port)):
            if v is not None:
                cmd += [flag, str(v)]
        if open_to_all:
            cmd.append("--open")
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        self._log = open(log, "w") if log else tempfile.TemporaryFile("w+")
        self.process = subprocess.Popen(cmd + list(extra), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=self._log, creationflags=flags)
        line = queue.Queue()
        threading.Thread(target=lambda: line.put(self.process.stdout.readline()), daemon=True).start()
        try:
            self.info = json.loads(line.get(timeout=8))
        except (queue.Empty, ValueError):
            self._end()
            why = ", see %s" % log
            if not log:
                self._log.seek(0)
                why = ". " + " ".join(self._log.read().split()).replace("Error: ", "", 1)
            self._log.close()
            raise RuntimeError("The MotionStage hub did not start" + why) from None

    @property
    def running(self):
        return self.process.poll() is None

    def stop(self):
        self._end()
        self._log.close()

    def _end(self):
        try:
            self.process.stdin.close()
            self.process.wait(timeout=3)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()
            self.process.wait()


class Host(TcpLink):
    """A link with the host role. Call `poll()` from your main loop."""

    def __init__(self, app, info=None, address="127.0.0.1", port=None, key=None):
        self.app = app
        hello = {"role": "host", "id": "host-" + uuid.uuid4().hex[:12], "name": app, "app": app,
                 "key": key or (info or {}).get("key", os.environ.get("MOTIONSTAGE_KEY", ""))}
        super().__init__(address, port or info["host_port"], hello)
        self.handles = {}

    def publish(self, name, subjects, timeline=None, takes_dir=None, can=()):
        r = self.request("stage.publish", {"name": name, "app": self.app, "subjects": subjects, "can": list(can),
                                           "timeline": timeline or {}, "takes_dir": takes_dir})
        self.handles = r["handles"]
        return self.handles

    def put(self, subject_id, subject):
        self.call("subject.put", {"id": subject_id, "subject": subject},
                  lambda r, e: r and self.handles.__setitem__(subject_id, r["handle"]))

    def drop(self, subject_id):
        self.handles.pop(subject_id, None)
        self.call("subject.drop", {"id": subject_id})


def camera(name, aspect=16 / 9, focal=35.0, focus=3.0, fstop=2.8, sensor=36.0):
    """The channels every MotionStage device knows how to show."""
    def ch(label, value, lo, hi, unit):
        return {"label": label, "value": value, "min": lo, "max": hi, "unit": unit}
    return {"name": name, "kind": "camera", "aspect": aspect, "channels": {
        "focal": ch("Focal length", focal, 8, 300, "mm"),
        "focus": ch("Focus", focus, 0.1, 1000, "m"),
        "fstop": ch("Aperture", fstop, 0.7, 32, "f"),
        "sensor": ch("Sensor width", sensor, 1, 100, "mm"),
    }}


__all__ = ["Host", "HubProcess", "LinkClosed", "camera", "find_hub"]
