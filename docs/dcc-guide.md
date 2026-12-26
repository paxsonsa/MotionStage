# Integrating a DCC

This guide shows how to write a MotionStage plugin for a DCC such as Houdini or Maya. The protocol calls this plugin the host. It has four jobs:

1. Publish the cameras and objects in the scene.
2. Apply the poses and values that the hub sends.
3. Render and send the camera views that someone is watching.
4. Turn takes into keyframes. This one is optional.

The hub handles pairing, networking, smoothing, scale, axis locks, recording and video encoding.

![The calls between a plugin and the hub, grouped by job](images/host-api.svg)

There are client libraries for Python and C++ with the same structure. The examples here use Python, and [C++](#c) lists the differences. For any other language, `examples/bare_host.py` shows how to write a host with a socket and JSON.

`examples/tiny_host.py` is a complete host in about 80 lines, and `cpp/examples/tiny_host.cpp` is the same in C++. Run one and connect the app or the [simulated phone](#testing-your-integration) to see how the parts fit together.

## Installing the client

The Python package is not on PyPI yet. To build it you need [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/). Run `scripts/build_sdk.py` in the [MotionStage repository](https://github.com/paxsonsa/MotionStage) and install the wheel from `dist/`. A host only needs the standard library.

If installing packages into your DCC is difficult, unzip the wheel and copy its `motionstage` folder into your plugin. The file `motionstage/bin/motionstage` has to stay executable. `unzip` preserves that, but Python's `zipfile` does not. Include the files from `motionstage-3.0.0.dist-info/licenses`.

## Starting the hub

```python
from motionstage import Host, HubProcess
from motionstage.host import camera

hub = HubProcess(name="My scene", data_dir="/path/to/hub-data")
host = Host("Houdini 21", hub.info)
```

`HubProcess` starts the hub as a separate process that exits together with the DCC. If the DCC crashes during a recording, the hub saves the take before it exits. The hub executable is part of the package, so users don't install anything else. If you store it somewhere else, pass its path as the first argument.

`data_dir` holds the hub's certificate and the list of paired devices. Use the same folder every time, or users have to pair their devices again. Several hubs can share one folder, so a device that paired with one scene can connect to the others.

## Publishing the scene

```python
host.publish(
    "shot010.hip",
    {"cam1": camera("Camera", aspect=16 / 9, focal=35)},
    {"fps": 24, "start": 1, "end": 240},
    takes_dir="/shots/010/takes",
    can=["pick"],
)
```

The keys, like `cam1`, are ids that you choose. Takes refer to them, so use ids that don't change when an object is renamed. The first camera in the list is camera A on the devices.

Each entry is a subject: a camera, a light or another object. Use `host.put(id, subject)` to add or change one and `host.drop(id)` to remove it.

A subject can have channels, which are numbers that devices can change. The app shows them on a wheel. Give each channel a readable `label` and a useful `min` and `max`, because the wheel covers that range. Values have to be finite, so send a large number as the focus distance of a camera that is focused at infinity.

`takes_dir` has to be an absolute path. The hub ignores a relative one and saves takes in its own data folder.

`can` lists the optional features your host supports. See [Optional features](#optional-features).

## Applying motion and settings

Call this from a timer on the DCC's main thread, about every 4 ms:

```python
stamp = {}  # the time of the newest pose for each subject

def tick():
    host.poll()
    for p in host.take_poses():
        move(p.handle, p.position, p.rotation)
        stamp[p.handle] = p.t
```

All callbacks run inside `host.poll()`, so your code never runs on a network thread and needs no locks. `take_poses` returns only the newest pose for each subject. A slow DCC skips poses instead of falling behind. `host.handles` maps your ids to the numbers in `p.handle`.

Positions are in metres with Y up, and cameras look down -Z. Rotations are quaternions in the order x, y, z, w. Convert them where you read and write poses. `motionstage.space.to_z_up` and `from_z_up` do this for DCCs with Z up, and the C++ client also has `to_unreal` and `from_unreal`. Pass `unit` if the scene is not in metres. It is the number of scene units in a metre, such as 100 for centimetres.

![Axes of the stage, of Z up DCCs like Blender, and of Unreal Engine](images/coordinates.svg)

Changes to channels arrive as patches:

```python
def on_patch(ops):
    for op in ops:
        path = op[0]
        if len(op) == 2 and path[0] == "subjects" and path[2:3] == ["channels"] and path[4:] == ["value"]:
            set_channel(path[1], path[3], op[1])

host.on_patch = on_patch
```

Also send the changes that an artist makes in the DCC. `publish` does not include positions, so call `host.send_pose(handle, seq, 0, position, rotation)` once for every subject after you publish it. Without this, the camera jumps to 0, 0, 0 when a device takes control. While an artist moves a camera, call `send_pose` about ten times a second. `seq` is a number that you increase with every call. The 0 after it is the time, which hosts don't set. When an artist changes the lens, call `host.put`. The hub ignores your poses for a subject while a device is moving it.

Subjects in `host.stage["motion"]` have hardware following them, such as a motion base. Send a pose for these on every tick in which they moved, including when an animation moved them.

## Following the timeline

The hub runs the timeline. It starts at frame 1, so send the frame that the DCC shows once after you publish, with `host.request("timeline.seek", {"frame": frame})`. Otherwise the DCC jumps to frame 1.

`host.frame_now()` returns the current frame, with a fraction while the timeline runs. Compare it with the frame that the DCC shows, and call this after `tick`:

```python
shown = None

def follow_timeline():
    global shown
    frame = int(host.frame_now())  # without the fraction, or the DCC evaluates the scene on every tick
    if frame != shown:
        shown = frame
        show_frame(frame)
```

When an artist moves the playhead in the DCC, call `host.notify("timeline.seek", {"frame": frame})`. Don't send back a frame that came from the hub. The hub refuses `timeline.seek` while it records.

When the frame rate or range of the scene changes, call `host.notify("timeline.set", {"fps": 24, "start": 1, "end": 240})`.

## Sending video

```python
import time

last = {}  # when each camera was last rendered

def send_video():
    views = host.stage["views"]
    if not views or not host.can_send_pixels:
        return
    now = time.monotonic()
    due = [v for v in views if now - last.get(v, 0) >= 0.9 / views[v]["fps"]]
    if not due:
        return
    id = min(due, key=lambda v: last.get(v, 0))
    last[id] = now
    handle = host.handles[id]
    width, height, pixels = render(id, views[id]["height"])
    host.send_pixels(handle, width, height, pixels, t=stamp.pop(handle, 0))
```

Call it from the same timer, after `tick`. It renders the camera that has waited longest, so one busy camera doesn't block the others.

`views` lists the cameras that need video, with the height and frame rate to use. It includes cameras that are being recorded, even when nobody is watching them.

Width and height have to be even and at least 64. The limit is the number of pixels in 3840 x 2160, in any shape. Pictures can be smaller than requested, which helps a slow scene keep its frame rate.

Pixels are raw RGBA with 8 bits per channel, with the color management of the DCC applied. HDR is not supported. If your GPU returns BGRA or starts with the bottom row, pass `bgra=True` or `bottom_up=True` instead of converting them.

Pass the `t` of the pose that the picture shows. The app uses it to measure the delay between a movement and its picture.

The hub accepts one picture at a time. Don't change the pixel buffer until `can_send_pixels` is true again.

## Optional features

Devices can ask the host to do things that only the DCC can do. Add the feature to `can` when you publish, and handle the call:

```python
from motionstage import CallFailed

def on_call(method, p, client):
    if method == "host.pick":
        hit = ray_cast(p["subject"], p["u"], p["v"])
        return {"hit": True, "depth": hit.depth, "name": hit.name} if hit else {"hit": False}
    raise CallFailed("unknown", "No method called " + method)

host.on_call = on_call
```

| Feature | Call | What the host does |
|---|---|---|
| `pick` | `host.pick` | Returns the distance to whatever is at a point in the picture. Used for tap to focus |
| `track` | `host.track` | Keeps focus on the object at that point |
| `focus` | none | Supports the `auto` and `off` focus modes. The `track` mode comes with `track` |
| `bake` | `host.bake` | Turns a take into keyframes |
| `camera` | `host.camera` | Adds a camera to the scene |
| `restart` | `host.restart` | Stops the hub and starts it again |

`u` and `v` go from 0 to 1 and start at the top left. `depth` is the distance in metres along the camera's view axis. The app hides features that are not in `can`.

`host.track` gets the same parameters as `host.pick` and returns `hit` and `name`. `host.bake` gets the id of the take in `take`. `host.camera` gets the id of the current camera in `from`, which can be missing, and returns the id of the new camera as `{"subject": id}`. [PROTOCOL.md](../PROTOCOL.md#hosts-1) lists all calls.

`session.py` in the [Blender add-on](https://github.com/paxsonsa/motionstage-blender) implements all of them. It is licensed under the GPL, so don't copy code from it into a plugin with a different license.

### Focus modes

The current mode is in `host.stage["subjects"][id]["focus"]["mode"]`:

- `manual`: use the distance in the `focus` channel. This is the default.
- `auto`: find a person in the frame and keep focus on them.
- `track`: keep focus on the object that `host.track` was called with.
- `off`: turn depth of field off.

While you follow something, report where it is so that the app can draw a box around it:

```python
host.notify("focus.set", {"subject": id, "target": "Ana", "at": [u, v], "depth": metres})
```

### Restarting the hub

When `host.restart` arrives, wait until `poll()` has returned, then stop the hub and start a new one with the old `hub.info["port"]` as `port`. The hub page and paired devices then reconnect by themselves.

## Takes

`host.request("take.get", {"take": id})` returns a take with one sample per frame for every subject. Write those samples as keyframes.

If `pose` of a subject is empty, no device moved it. Write only its channels and keep its own animation.

The hub also saves each take in `takes_dir` as an `.mstake` file, with a movie for each camera that a device operated. The titles of the shots are in `shots.json` in the same folder, so move that file together with the takes. [PROTOCOL.md](../PROTOCOL.md#take-files) describes the files.

If someone turns a take into keyframes from inside the DCC, tell the hub, so the hub page can mark it:

```python
host.notify("take.edit", {"take": id, "sent": True})
```

## The hub page

The hub includes a web page for monitoring and takes. Add a button to your plugin that opens `hub.info["page"]` in a browser. The address contains an access key, so open it directly and don't ask users to type it.

## C++

The C++ client is `cpp/motionstage.hpp` and `cpp/motionstage.cpp`. Add both files to your plugin and ship the hub executable with it. They need C++17 and no other library, and they work without exceptions and RTTI.

```cpp
#include "motionstage.hpp"
using namespace motionstage;

Hub hub;
Host host;
if (Error e = hub.start({plugin_folder + "/motionstage", "My scene", "/path/to/hub-data"})) return fail(e.message);
if (Error e = host.connect("Houdini 21", hub.info())) return fail(e.message);

host.publish("shot010", Json::object({{"cam1", camera("Camera")}}),
             Json::object({{"fps", 24}, {"start", 1}, {"end", 240}}), "/shots/010/takes", {"pick"});
```

Call this from your main loop:

```cpp
host.poll();
for (Pose p : host.take_poses()) {
    // Houdini uses the same axes as the stage. For other DCCs, call to_z_up(p) or to_unreal(p) here
    move(host.id(p.handle), p);
}
```

The method names are the same as in Python. These parts are different:

- Errors are returned as `Error` values and never thrown.
- `host.stage()` returns a `Json` value. Reading a missing key returns an empty value, so `host.stage()["views"]["cam1"]` is safe when nobody is watching.
- `on_call` returns a `Result` that holds either a value or an error.
- `host.handle("cam1")` and `host.id(1)` convert between ids and handles.
- `send_pose(handle, position, rotation)` has no `seq` and no time. The client counts by itself.
- `send_pixels` takes `bgra` and `bottom_up` as a `PixelLayout`, for example `{true, false}`. It returns false while the hub is busy with the previous picture. Keep the buffer until `can_send_pixels()` is true again.

## Testing your integration

`motionstage.check` connects a simulated phone to your host and tests its features. It runs outside the DCC and needs Python 3.10 or newer. Install the wheel with the `device` extra, then run it:

```bash
pip install "dist/motionstage-3.0.0-py3-none-macosx_11_0_arm64.whl[device]"
python -m motionstage.check "motionstage://192.168.1.5:7788?fp=...&code=123456"
```

`host.request("hub.pairing")["url"]` returns the link. Use a scene you don't need, because the check moves a camera, records a take, turns it into keyframes and adds a camera. It takes about 15 seconds:

```
ok    Picture      640 x 360, the first one after 437 ms
FIX   Motion       No picture says which pose it shows. Pass on the `t` of the pose, or the app cannot measure the delay
ok    Hold         The camera stays where it was let go
FIX   Lens         Focal length was set to 43.75 and went to 35 by itself. Take over what `on_patch` tells you before you `put` the camera again
```

The exit code is 0 when there is nothing to fix, so you can run it in automated tests.

The check only sees what reaches the hub. Test these yourself:

- The picture is the right way up, and walking, panning and tilting move the camera in the right direction.
- Changing the focal length changes the rendered picture.
- The DCC's timeline follows when you play the scene from a device.
- Keyframes from a take are on the right frames.
- Takes are saved in the folder you expect.
- If your plugin supports `restart`, the hub page and the devices reconnect after you restart the hub from the hub page.

`python -m motionstage.device "motionstage://..."` connects a simulated phone that flies a camera in a circle until you stop it.

## Troubleshooting

| Problem | Likely cause |
|---|---|
| No picture arrives | The width or height is odd or below 64. The hub drops these pictures without an error |
| The connection closes when you send a picture | The picture is larger than 3840 x 2160 |
| The connection closes after a value changes, or `put` has no effect in C++ | A value is infinite or not a number |
| The camera jumps back when a device releases it | The plugin sends its own old pose instead of the one it received |
| The lens or the timeline jumps back | The plugin sends an old value after the hub changed it. Apply changes from `on_patch` before you call `put` or `timeline.seek` |
| One camera's video stops when several are open | The cameras are rendered in a fixed order. Render the one that has waited longest |
| `host_taken` when connecting | Another DCC is connected to the same hub, or your plugin did not call `host.close()` before it connected again |
| `PermissionError` when the hub starts | The hub file is not executable |
| A renamed camera loses its operator and marks | It was dropped and added again. Call `put` with the same id |

## Distributing your integration

Publish your integration in your own repository, under any license. To have it listed in the MotionStage README, open a pull request.

The hub, clients and examples are licensed under the Apache License 2.0 and can be part of free and commercial products. Include `LICENSE` and `NOTICE`, and the two `THIRD_PARTY` files if you ship the hub.

On macOS the hub uses the system's H.264 encoder. On Windows and Linux it uses Cisco's OpenH264, built from source. The OpenH264 license does not include H.264 patent rights.
