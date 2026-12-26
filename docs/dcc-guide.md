# Putting a new DCC on stage

A host is the part that lives inside Houdini, Maya, Unreal or whatever you use. It does four jobs:

1. Tell the hub what is in the scene.
2. Apply the poses and values the hub sends.
3. Send pictures of any camera somebody is watching.
4. Turn takes into keyframes, if you want that.

The hub does the rest. It handles pairing, networking, smoothing, scale, axis locks, recording and H.264.

There is a client for Python and one for C++, and they work the same way. The guide shows Python. [In C++](#in-c) has the differences.

`examples/tiny_host.py` is a whole host in about 80 lines, and `cpp/examples/tiny_host.cpp` is the same thing in C++. If your software speaks neither, `examples/bare_host.py` shows the bare messages with nothing but a socket. Run one, connect the app or the pretend phone from [Check your work](#check-your-work), then come back here. Paths in this guide are the ones in https://github.com/paxsonsa/MotionStage.

## Start a hub

```python
from motionstage import Host, HubProcess
from motionstage.host import camera

hub = HubProcess(name="My scene", data_dir="/somewhere/that/stays")
host = Host("Houdini 21", hub.info)
```

The hub is a program of its own, and the `motionstage` package has it inside. Ship it with your plugin, so people install one thing. If you keep it somewhere else, pass its path first. Keep the same `data_dir` between runs. The hub's certificate and paired devices live there, and a new folder means everyone has to pair again. Two hubs can use the folder at the same time, for example when somebody has two scenes open. A phone that has paired with one then gets into the other too.

The package is not on PyPI yet. Until it is, run `scripts/build_sdk.py` and install the wheel it puts in `dist/`.

It only uses the standard library. If your DCC makes it hard to install packages, unzip the wheel and copy its `motionstage` folder into your plugin. Take the files in `motionstage-3.0.0.dist-info/licenses` along too.

## Say what is in the scene

```python
host.publish(
    "shot010.hip",
    {"cam1": camera("Camera", aspect=16 / 9, focal=35)},
    {"fps": 24, "start": 1, "end": 240},
    takes_dir="/shots/010/takes",
    can=["pick"],
)
```

The keys are your own ids. Pick something that survives a rename, because takes refer to it. List the main camera first, since devices call the first one A.

`host.put(id, subject)` adds or changes one. `host.drop(id)` removes it. A subject can have any float as a channel, and the app can put it on a wheel. Give it a `label` people understand and a real `min` and `max`, because the wheel covers that range.

## Run the loop

Call this from a timer on your main thread, as often as your DCC lets you. Every 4 ms is good. Network threads never call your code, so nothing here needs a lock.

```python
def tick():
    host.poll()
    for p in host.take_poses():
        move(p.handle, p.position, p.rotation)
        stamp[p.handle] = p.t
```

`host.handles` maps your ids to the numbers in `p.handle`. `take_poses` gives you only the newest pose per subject, so a slow DCC skips poses and never falls behind.

Stage space is metres, Y up, and cameras look down -Z. If your world is Z up, use `motionstage.space.to_z_up` and `from_z_up`.

Lens changes arrive as patches:

```python
def on_patch(ops):
    for op in ops:
        path = op[0]
        if len(op) == 2 and path[0] == "subjects" and path[2:3] == ["channels"] and path[4:] == ["value"]:
            set_channel(path[1], path[3], op[1])

host.on_patch = on_patch
```

When an artist moves a camera in your DCC, send it with `host.send_pose(handle, seq, 0, position, rotation)`. Ten times a second is enough. When they change a lens, use `host.put`. The hub ignores your poses for a subject while a device is flying it.

Subjects in `host.stage["motion"]` have a machine following them, like a motion base that leans with a car. Send those on every tick in which they moved, even if an animation moved them.

## Send pictures

```python
for id, view in host.stage["views"].items():
    if host.can_send_pixels:
        pixels = render(id, view["height"])
        host.send_pixels(host.handles[id], width, height, pixels, t=stamp.pop(host.handles[id], 0))
```

`views` lists the cameras somebody is watching, with the height and frame rate they asked for. Pixels are raw RGBA. Pass `bgra=True` or `bottom_up=True` if that is what your GPU gives you, and skip the conversion.

Pass the pose's `t` along with the picture that shows it. The app uses it to measure the delay between a movement and the picture of it.

Two things to get right:

- With several cameras open, render the one that has waited longest. The hub takes one picture at a time, so going through them in a fixed order means a busy camera blocks the others.
- Do not touch the pixel buffer until `can_send_pixels` is true again.

## Answer calls

Devices can ask you for things only the DCC can do:

```python
from motionstage import CallFailed

def on_call(method, p, client):
    if method == "host.pick":
        hit = ray_cast(p["subject"], p["u"], p["v"])
        return {"hit": True, "depth": hit.depth, "name": hit.name} if hit else {"hit": False}
    raise CallFailed("unknown", "No method called " + method)

host.on_call = on_call
```

`u` and `v` go from 0 to 1, from the top left. `depth` is in metres along the camera's view axis, because that is how lenses focus. Only list a method in `can` if you answer it. The app hides what you leave out.

`host.track`, `host.bake` and `host.camera` are optional. `PROTOCOL.md` describes them, and `session.py` in the [Blender add-on](https://github.com/paxsonsa/motionstage-blender) has a working version of each. That file is under the GPL, so read it for the idea and write your own if your plugin has other terms.

## Focus, if your DCC can help

Add `focus` to `can` and the app offers Auto and Off. The mode is in `host.stage["subjects"][id]["focus"]["mode"]`.

- `auto`: find a person in the frame and keep focus on them.
- `track`: keep focus on what `host.track` was called with.
- `off`: turn depth of field off.

While you follow something, tell the app where it is so it can draw a box there:

```python
host.notify("focus.set", {"subject": id, "target": "Ana", "at": [u, v], "depth": metres})
```

## The hub page

The hub has a web page with the live picture, all takes and its settings. You get it for free. Open `hub.info["page"]` in a browser from a button in your plugin. The address has a key in it, so people cannot type it from memory.

If you can stop the hub and start a new one, add `restart` to `can` and do that when `host.restart` arrives. Do it after `poll()` returns, since you are still on the old link while you answer. Pass the old `hub.info["port"]` as `port`, so an open page and paired devices find the new hub.

The page marks takes that are keyframes already. When somebody keys a take from inside your DCC, tell the hub:

```python
host.notify("take.edit", {"take": id, "sent": True})
```

The hub films every camera that somebody moves during a recording, so `views` lists those cameras too, even with nobody watching.

## Take files

`host.request("take.get", {"take": id})` returns a take with one sample per frame for every subject. Write those as keys and you are done. The same data is on disk in `takes_dir`, one `.mstake` file per take, with a movie per camera next to it. If you move the folder, bring `shots.json` along, it has the names of the shots.

## In C++

Unreal plugins, Houdini HDK code and anything else in C++17 can use `cpp/motionstage.hpp` and `cpp/motionstage.cpp`. Add those two files to your plugin and put the hub program next to it. They need no other library, throw no exceptions and use no RTTI.

```cpp
#include "motionstage.hpp"
using namespace motionstage;

Hub hub;
Host host;
if (Error e = hub.start({plugin_folder + "/motionstage", "My scene", "/somewhere/that/stays"})) return fail(e.message);
if (Error e = host.connect("Houdini 21", hub.info())) return fail(e.message);

host.publish("shot010", Json::object({{"cam1", camera("Camera")}}),
             Json::object({{"fps", 24}, {"start", 1}, {"end", 240}}), "/shots/010/takes", {"pick"});
```

Then call this from your main loop:

```cpp
host.poll();
for (Pose p : host.take_poses()) {
    to_unreal(p);  // or to_z_up. Houdini has the same axes as the stage
    move(host.id(p.handle), p);
}
```

The names are the ones from Python. These things are different:

- Nothing throws. Look at the `Error` you get back.
- `host.stage()` is a `Json`. Reading something that is missing gives you an empty value, so `host.stage()["views"]["cam1"]` is safe when nobody is watching.
- `on_call` returns a `Result`, with either a value or an error in it.
- `host.handle("cam1")` and `host.id(1)` translate between your ids and handles.
- `send_pixels` returns false when the hub is still busy with the last picture. Keep the buffer until `can_send_pixels()` is true again.

Its tests pass on macOS, Windows and Linux. Nobody has put it in Unreal or Houdini yet.

## Check your work

Start your host and let a pretend phone go over it:

```bash
pip install "motionstage[device]"
python -m motionstage.check "motionstage://192.168.1.5:7788?fp=...&code=123456"
```

`host.request("hub.pairing")["url"]` gives you that link. Use a scene you can throw away, because the check flies the first camera, records a take, turns it into keyframes and adds a camera. After 15 seconds you know what works and how to fix the rest:

```
ok    Picture      640 x 360, the first one after 437 ms
FIX   Motion       No picture says which pose it shows. Pass on the `t` of the pose, or the app cannot measure the delay
ok    Hold         The camera stays where it was let go
FIX   Lens         Focal length was set to 43.75 and went to 35 by itself. Take over what `on_patch` tells you before you `put` the camera again
```

The exit code is 0 when there is nothing to fix, so you can run it in your own tests. It cannot see whether your picture is right side up or your axes are the right way round. Look at those yourself.

To see a camera move on its own, `python -m motionstage.device "motionstage://..."` flies it in a circle until you stop it.

## Where your integration lives

In your own repository. You do not need our permission or a change to the hub. Tell us about it and we will link to it.

The hub, the protocol, the clients and the examples are under the Apache License 2.0. You can use them in free and commercial products. Ship our `LICENSE` and `NOTICE` with them, and the two `THIRD_PARTY` files if you ship the hub. The Blender add-on is under the GPL 3.0 or later.

The Mac hub encodes H.264 with what is in macOS. The Windows and Linux hubs use Cisco's OpenH264, built from source. Its license says nothing about H.264 patents.
