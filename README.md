<img src="docs/images/icon.png" width="96" alt="The MotionStage icon, a tilted frame with a level horizon">

# MotionStage

MotionStage is an open protocol for virtual production, and the hub that speaks it. It puts phones, iPads, motion bases and homemade controllers into one live 3D scene, whatever software that scene is in.

![The hub page in a browser. A phone films a red car on a coast road, and two more cameras wait below](docs/images/hub-live.jpg)

A phone flies the camera and shows you the shot. Every take becomes keyframes. A knob can turn the sun, and a motion base can lean with the car you are filming. Blender works today, with the [Blender add-on](https://github.com/paxsonsa/motionstage-blender). The protocol knows nothing about Blender, so anything else can join.

## The protocol

It is called MSP/3, and all of it is in [PROTOCOL.md](PROTOCOL.md).

```mermaid
flowchart LR
    phone["iPhone, iPad"] <-->|"QUIC, one UDP port"| hub
    pi["Raspberry Pi with an Arduino"] <-->|QUIC| hub
    hub(["hub"]) <-->|"TCP, same computer"| host["Blender, or your software"]
    hub <-->|WebSocket| page["hub page in a browser"]
```

- A **device** moves things, turns values, watches cameras, or follows an object to move something real.
- The **host** is your 3D software. It says what is in the scene, puts things where the hub tells it to and sends pictures. That takes one TCP connection and JSON, so you can write one without any library.
- The **hub** sits in between and does the work both sides would otherwise repeat. It does pairing, smoothing, axis locks, recording, video encoding and movies of every take.

Everybody has a copy of the same document, called the stage. It says what is in the scene, who moves what, where the timeline is and which takes exist. You change it with a call, and everybody gets the change.

```json
{"t":"call","id":7,"m":"channel.set","p":{"subject":"lamp","channel":"power","value":75}}
{"t":"patch","rev":42,"ops":[[["subjects","lamp","channels","power","value"],75]]}
{"t":"ret","id":7,"ok":true,"r":{}}
```

Motion skips the JSON. A pose is 44 bytes in a datagram of its own. Every picture has its own stream, so if a piece of one gets lost, only that camera waits for it. Space is in metres with Y up for everybody, and only the host converts it.

The protocol only grows. We add things and never change or remove them, so an app from two years from now still works with today's hub.

## Put your software on stage

The Python package is not on PyPI yet. Until it is, run `scripts/build_sdk.py` and `pip install` the wheel from `dist/`. Devices also need Python 3.10 and `pip install "aioquic>=1.9.1"`.

```python
import time
from motionstage import Host, HubProcess

hub = HubProcess(name="My scene", data_dir="/somewhere/that/stays")
host = Host("My software", hub.info)
host.publish("Living room", {"lamp": {"name": "Lamp", "kind": "light", "channels": {
    "power": {"label": "Brightness", "value": 40, "min": 0, "max": 100, "unit": "W"}}}})
print(host.request("hub.pairing")["url"])

while not host.closed:
    host.poll()
    for p in host.take_poses():
        print("Somebody moved the lamp to", p.position)
    time.sleep(0.004)
```

That is a working host. Devices can see the lamp, move it and dim it. [The guide](docs/dcc-guide.md) adds cameras, pictures and keyframes, and it has the same thing in C++ for Unreal and Houdini. `python -m motionstage.check` then tries your host with a pretend phone and tells you what to fix.

Your integration lives in your own repository, under any license you like.

## Put your hardware on stage

```python
from motionstage.device import Device

stage = Device("motionstage://192.168.1.5:7788?fp=...&code=123456", "Brightness knob")
stage.request("channel.set", {"subject": "lamp", "channel": "power", "value": 75})
```

A Raspberry Pi can do this by itself. An Arduino needs a Pi or a computer to speak for it over USB. [examples/hardware](examples/hardware) has a small motion base with three servos and two knobs. The servos follow a car in the scene, and you can put its steering on a knob. You can try it without owning any of that, because it draws the motion in your terminal when no board is plugged in.

## Examples

| Run this | What it shows |
|---|---|
| [`examples/bare_host.py`](examples/bare_host.py) | The messages themselves. A host with a socket, JSON and no MotionStage code |
| [`examples/tiny_host.py`](examples/tiny_host.py) | A host with a camera and live pictures, in plain Python. [The same in C++](cpp/examples/tiny_host.cpp) |
| [`examples/hardware/bridge.py`](examples/hardware/bridge.py) | Motion going out to an Arduino, and knobs coming in |
| [`examples/hardware/road.py`](examples/hardware/road.py) | A car on a bumpy road, for the bridge to follow |
| `python -m motionstage.device` | A pretend phone that flies a camera in a circle |
| [motionstage-blender](https://github.com/paxsonsa/motionstage-blender) | A complete integration |

To see it move, you need Rust and [uv](https://docs.astral.sh/uv/). Start a host. It prints a pairing link and the address of its hub page. Open the page, then give the link to the pretend phone in a second terminal.

```bash
(cd hub && cargo build --release)
python3 examples/tiny_host.py
cd python && uv run --extra device python -m motionstage.device "motionstage://..."
```

## Filming with it

[Filming with MotionStage](docs/filming.md) explains the app and the hub page. For Blender, start with the [add-on](https://github.com/paxsonsa/motionstage-blender).

![Blender with the MotionStage tab open. It lists two devices, a motion base, three cameras and the car](docs/images/blender.jpg)

The pictures on this page come from a real Blender and a real hub. The phone, the iPad and the motion base in them are scripts.

The iPhone and iPad app is a separate product and its code is not public. It is not in the App Store yet.

## What is in here

| Folder | What is in it |
|---|---|
| `PROTOCOL.md` | Everything that goes over the wire |
| `hub/` | The hub, in Rust. The hub page is in `hub/web` |
| `python/` | The Python client, with the hub inside |
| `cpp/` | The C++ client, in two files |
| `examples/` | The examples from above |
| `docs/` | Guides for people who write integrations, film or make a release |

The hub is a program of its own. The host starts it and it exits when the host does. If your 3D software crashes, the hub still saves the take you were recording.

## Packages

```bash
scripts/build_sdk.py        # the Python package and the C++ client, both with the hub inside
```

That needs Rust and uv. It writes to `dist/`, for the system you run it on. `docs/releasing.md` is the list for a release.

## Tests

You need uv, and CMake for the C++ client.

```bash
(cd hub && cargo test && cargo build --release)          # the others need this build
(cd cpp && cmake -B build && cmake --build build && MOTIONSTAGE_HUB=../hub/target/release/motionstage build/client_test)
(cd python && uv run --with pytest --with aioquic python -m pytest)
```

GitHub runs them on macOS, Windows and Linux. The one with the Arduino sketch skips Windows.

## Known limits

- The app has filmed over Wi-Fi with one real iPad. With Blender it has only run in the iOS simulator.
- Nobody has filmed on Windows or Linux yet. The tests pass there.
- Nobody has put the C++ client in Houdini yet.
- The hardware example has not run on a real Arduino or Pi. Its tests run the sketch on a computer.
- A device cannot change the values of a camera that another device is flying, so a separate focus wheel does not work yet.
- One hub takes one host.
- Marks and saved positions disappear when you stop the stage.
- Timecode is the time of day on the computer. Nothing reads timecode from other gear yet.
- The hub page only opens on the computer the hub runs on, and it has only run in Chrome.
- A movie takes about 1.3 MB a second at 1080p and 24 frames a second, and more at higher frame rates. Nothing cleans up old movies.

## License

Apache License 2.0, see `LICENSE`. You can use all of this for anything, paid work included, change it and pass it on. If you ship it or build on it, keep the copyright lines and pass on the `LICENSE` and `NOTICE` files.

The MotionStage name and icon are not part of that. Use them to talk about MotionStage, and pick your own if you ship a changed version.

The app is not part of this. It is Copyright 2026 Andrew Paxson, all rights reserved. The Blender add-on is under the GPL 3.0 or later.
