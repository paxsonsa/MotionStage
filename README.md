<img src="docs/images/icon.png" width="96" alt="MotionStage icon">

# MotionStage

MotionStage is an open protocol and server for virtual production. It connects phones, tablets and hardware to a scene in your 3D software (DCC). You can use an iPhone or iPad as a virtual camera with a live view of the scene, run several devices at once, and connect motion bases and control knobs.

Blender has a plugin today. You can write one for any other DCC with the Python or C++ client.

![Phones, tablets and hardware connect to the hub over the network. The hub, the DCC and the hub page run on your computer](docs/images/overview.svg)

The **hub** is a server that runs next to the DCC. It handles connections, motion smoothing, recording and video encoding. A **host** is the plugin inside the DCC. It tells the hub what is in the scene, moves the cameras and objects, and renders the views. **Devices** are the phones, tablets and controllers that connect over the network.

All of them use the [MotionStage Protocol](PROTOCOL.md) (MSP/3).

## Features

- Use a phone or tablet as a virtual camera. The device shows the rendered view and controls focus, focal length and aperture.
- Run several devices at once. One device operates each camera, and the others can watch it or ask for control.
- Record takes. A take is one recording with the motion, the camera settings and a movie of each camera that a device operated. A plugin can turn it into keyframes.
- Change values in the scene from a device, such as the brightness of a light.
- Connect hardware. A motion base can follow an object in the scene, and a knob can change a value.
- Monitor cameras, review takes and manage devices in the browser, on the hub page.

![The hub page with a live camera view, the takes of the current shot and three cameras](docs/images/hub-live.jpg)

*The hub page in a browser, showing the [coast road example scene](https://github.com/paxsonsa/motionstage-blender#example-scene) from Blender. The [filming guide](docs/filming.md#the-hub-page) describes the page.*

## How it works

A device sends its position to the hub about 60 times a second. The hub applies scale, smoothing and axis locks, and passes the result to the plugin. The plugin moves the camera, renders the view and gives the pixels back to the hub, which encodes them and streams them to the device.

![One camera move, from the phone through the hub to the DCC and back as video](docs/images/round-trip.svg)

Each device uses a single QUIC connection on one UDP port. Motion and video travel separately inside it, so a lost video packet does not delay the camera.

The hub keeps a shared description of the scene, called the stage. It contains the cameras and objects, who operates them, the timeline and the takes. Devices, the plugin and the hub page change the stage by calling methods on the hub, and the hub sends every change to all of them.

![An iPad changes a value. The hub updates the stage and sends the same patch to every client](docs/images/stage-updates.svg)

Fields and methods can be added to MSP/3 but not changed or removed, so older plugins and newer apps keep working together.

## Integrations

| DCC | Plugin |
|---|---|
| Blender 4.2 or newer | [motionstage-blender](https://github.com/paxsonsa/motionstage-blender) |
| Unreal Engine 5 | In development |
| Houdini, Maya and others | None yet. The [integration guide](docs/dcc-guide.md) explains how to write one |

The MotionStage app for iPhone and iPad is a separate, closed source product and is not on the App Store yet.

## Quick start

To use MotionStage with Blender, follow the installation steps of the [Blender add-on](https://github.com/paxsonsa/motionstage-blender#installing).

You can also try it without a DCC or the app. The repository includes a small example host and a simulated phone. You need Python 3.9 or newer, [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/). Build the hub and start the example host:

```bash
git clone https://github.com/paxsonsa/MotionStage
cd MotionStage
(cd hub && cargo build --release)
python3 examples/tiny_host.py
```

It prints a pairing link and the address of the hub page. Open the hub page in a browser. Then open a second terminal in the `MotionStage` folder and connect the simulated phone. Replace `motionstage://...` with the pairing link:

```bash
cd python && uv run --python ">=3.10" --extra device python -m motionstage.device "motionstage://..."
```

The simulated phone takes control of the camera and flies it in a circle.

## Writing an integration

An integration publishes the scene, applies the motion it receives and sends rendered frames. The Python client is not on PyPI yet, so [build and install it](docs/dcc-guide.md#installing-the-client) first. This example adds a light that devices can move and dim:

```python
import time
from motionstage import Host, HubProcess

hub = HubProcess(name="My scene", data_dir="/path/to/hub-data")
host = Host("My DCC", hub.info)
host.publish("Living room", {"lamp": {"name": "Lamp", "kind": "light", "channels": {
    "power": {"label": "Brightness", "value": 40, "min": 0, "max": 100, "unit": "W"}}}})
print(host.request("hub.pairing")["url"])

while not host.closed:
    host.poll()
    for pose in host.take_poses():
        print("Lamp moved to", pose.position)
    time.sleep(0.004)
```

The [integration guide](docs/dcc-guide.md) covers cameras, video, keyframes and the C++ client. When your plugin runs, `python -m motionstage.check "<pairing link>"` tests it with a simulated phone and reports what to fix.

Integrations live in their own repositories, under any license.

## Connecting hardware

Any program that can open a QUIC connection can be a device. The Python client has a `Device` class for this. It needs Python 3.10 or newer and the client's `device` extra, which installs a QUIC library:

```python
from motionstage.device import Device

stage = Device("motionstage://192.168.1.5:7788?fp=...&code=123456", "Brightness knob")
stage.request("channel.set", {"subject": "lamp", "channel": "power", "value": 75})
```

[examples/hardware](examples/hardware) connects an Arduino through a Raspberry Pi. It has a three-axis motion base that follows an object in the scene and two knobs that control values.

## Documentation

The documentation is also at [paxsonsa.github.io/MotionStage](https://paxsonsa.github.io/MotionStage/), with a page for each document.

| Document | Contents |
|---|---|
| [PROTOCOL.md](PROTOCOL.md) | The MSP/3 specification |
| [Integration guide](docs/dcc-guide.md) | Adding MotionStage to a DCC, in Python or C++ |
| [Filming guide](docs/filming.md) | Using the app and the hub page |
| [Hardware guide](examples/hardware) | Motion bases, knobs, Arduino and Raspberry Pi |
| [Hub page design](docs/hub-page.md) | How the hub page is organized, for contributors |
| [Releasing](docs/releasing.md) | Steps for making a release |

## Repository layout

| Path | Contents |
|---|---|
| `hub/` | The hub, in Rust. The hub page is in `hub/web` |
| `python/` | Python client for hosts and devices |
| `cpp/` | C++17 client for hosts, two files without dependencies |
| `examples/tiny_host.py` | A host with a camera and live video. `cpp/examples/tiny_host.cpp` is the same in C++ |
| `examples/bare_host.py` | A host that uses only a socket and JSON, without the client library |
| `examples/hardware/` | Arduino motion base and knobs |

## Building and testing

`scripts/build_sdk.py` builds the Python package and the C++ client into `dist/`. Both include the hub for the system you build on.

To run the tests you need Rust, uv and CMake:

```bash
(cd hub && cargo test && cargo build --release)
(cd cpp && cmake -B build && cmake --build build && MOTIONSTAGE_HUB=../hub/target/release/motionstage build/client_test)
(cd python && uv run --with pytest --with aioquic python -m pytest)
```

The C++ and Python tests use the release build of the hub, so run the first line first.

`scripts/build_site.py` builds the documentation site from the Markdown files, and `scripts/draw_diagrams.py` draws the diagrams. GitHub updates the site after each push to `main`.

## Status

MotionStage is in active development. There are no packaged releases yet, so you have to build it from source. It is developed on Apple silicon Macs. Windows and Linux support is experimental, and CI runs the tests on all three systems.

Not supported yet:

- HDR. Live video and movies are 8-bit H.264.
- Focus and lens control from a second device while another device operates the camera.
- External timecode and genlock. Timecode is the computer's time of day.
- Several DCCs on one hub.
- Access to the hub page from another computer.
- Keeping saved camera positions and saved focus or lens values after the hub stops.

## License

MotionStage is licensed under the [Apache License 2.0](LICENSE). You can use, modify and distribute it, including in commercial products. If you distribute it, include the `LICENSE` and `NOTICE` files and keep the copyright notices.

The license does not cover the MotionStage name and icon. The Blender add-on has its own license, the GPL 3.0 or later.
