# MotionStage for Python

Put your 3D software on a [MotionStage](https://github.com/paxsonsa/MotionStage) stage, so people can film its scenes with a phone or an iPad. The hub, the program that talks to the phones, is inside this package.

```python
from motionstage import Host, HubProcess
from motionstage.host import camera

hub = HubProcess(name="My scene", data_dir="/somewhere/that/stays")
host = Host("My DCC", hub.info)
host.publish("shot010", {"cam1": camera("Camera")}, {"fps": 24, "start": 1, "end": 240})
```

[The guide](https://github.com/paxsonsa/MotionStage/blob/main/docs/dcc-guide.md) has the rest. When your integration runs, let a pretend phone go over it. The package is not on PyPI yet, so until it is, run `scripts/build_sdk.py` and give pip the wheel from `dist/`:

```bash
pip install "motionstage[device]"
python -m motionstage.check "motionstage://192.168.1.5:7788?fp=...&code=123456"
```

A host needs only Python 3.9 and its standard library. `[device]` adds `aioquic`, which pretend phones need, and that takes Python 3.10.
