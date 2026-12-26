# MotionStage for Python

The Python client for [MotionStage](https://github.com/paxsonsa/MotionStage), an open protocol and server for virtual production. Use it to add MotionStage to a DCC, or to connect your own hardware. The package includes the hub.

```python
from motionstage import Host, HubProcess
from motionstage.host import camera

hub = HubProcess(name="My scene", data_dir="/path/to/hub-data")
host = Host("My DCC", hub.info)
host.publish("shot010", {"cam1": camera("Camera")}, {"fps": 24, "start": 1, "end": 240})
```

The [integration guide](https://github.com/paxsonsa/MotionStage/blob/main/docs/dcc-guide.md) explains how to apply motion, send video and turn takes into keyframes.

## Installing

The package is not on PyPI yet. To build it you need [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/). Run `scripts/build_sdk.py` in the MotionStage repository and install the wheel from `dist/`.

A host needs Python 3.9 or newer and no other packages. Devices need Python 3.10 or newer and `aioquic`, which the `device` extra installs.

## Testing an integration

`motionstage.check` connects a simulated phone to your host and reports what to fix:

```bash
pip install "dist/motionstage-3.0.0-py3-none-macosx_11_0_arm64.whl[device]"
python -m motionstage.check "motionstage://192.168.1.5:7788?fp=...&code=123456"
```
