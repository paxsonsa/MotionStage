# MotionStage

Film your 3D scene with a phone or an iPad. You see the shot live on the device, walk around to move the camera, touch things to focus on them, and every take you record turns into keyframes.

Blender works today, with the [Blender add-on](https://github.com/paxsonsa/motionstage-blender). The app and the hub know nothing about Blender, so other software can join by writing a small host in Python or C++. `docs/dcc-guide.md` shows how.

This repository has the hub, the protocol and the clients that other software needs. The iPhone and iPad app is a separate product and its code is not public. It is not in the App Store yet.

## Try it

To film in Blender, install the [Blender add-on](https://github.com/paxsonsa/motionstage-blender). Its README has the steps. Then click Start stage in Blender and scan the code with the app. You only pair once per device. You can also pick the stage in the app and wait for somebody to say yes on the hub page.

Without the app you can still see it work. `examples/tiny_host.py` is a small host. It prints a link and the address of its hub page. Open the page to watch, and give the link to a pretend phone in a second terminal. It flies the camera in a circle. This needs Rust and [uv](https://docs.astral.sh/uv/).

```bash
(cd hub && cargo build --release)
python3 examples/tiny_host.py
cd python && uv run --extra device python -m motionstage.device "motionstage://..."
```

## Using the app

The camera follows you as soon as you are on stage. The screen only shows what you can use at that moment, so most buttons go away while you record or watch a take.

- **Wheels** sit on the left edge, up to two of them. Drag one to turn it, and slide your thumb toward the middle for finer control. Tap a number to go there. Tap the wheel's name to pick what it drives: focus, lens, iris, scale, smoothing, or anything you exposed in the scene, like a gate or the sun.
- Tap Focus, Lens or Iris at the top to put a wheel away or bring it back.
- **Marks.** Press Mark next to the value and the wheel gets a flag. Tap the flag later and the wheel travels there. You set how long that takes in the wheel's menu.
- **Focus.** Tap the picture to focus on that spot. Double tap to keep focus on whatever is there while it moves. Auto finds people by itself. Off makes everything sharp.
- **Hold** freezes the camera so you can walk back. Tap it again to pick the camera up. You can also keep your thumb on it, move, and let go.
- **Record** is the red button. When you stop, the take goes onto Blender's timeline as a new action and the app offers to play or circle it. Earlier takes stay in the file. A take that lost its connection or tracking gets a yellow note with the frame.
- **Monitor** has peaking, false color, zebra, guides, frame lines and the quality of the live picture.
- **Motion** has scale, smoothing, axis locks, thumbsticks and what this device moves. At a scale of 10, one step in your room is ten on stage.
- Tap the timecode for the slate, the frame rate, and to play the scene.
- **Takes** plays any take back through the scene. Press and hold one to rename it, remove it or key it onto the timeline.

On a phone, tap the camera letter to change camera or save a position. An iPad shows all cameras along the bottom, and Cameras shows them big.

Several devices can be on stage together. Each camera has one operator and anyone can watch, or ask for control. If your Wi-Fi drops, the hub keeps your camera for ten seconds and a recording keeps going.

In Blender, select any object and tick "Put on stage" to move it like a camera. To put any other number on a wheel, right-click it in Blender and choose "Put on MotionStage".

## The hub page

Click Hub page in Blender's MotionStage tab and a browser opens with the live picture, every take you have and the hub's settings. Use it as a monitor, or as the place to go through takes at the end of the day.

- **Live** is black. The row below has the takes of this shot, and the cameras on the right. Click a camera to see it. R records.
- **Review** is gray. Click any take to play it, and the small live picture in the corner takes you back. Space plays, the arrow keys go frame by frame, `[` and `]` go to the take before and after, `{` and `}` to the shot before and after.
- The grid button, or D, shows all takes by day and shot. Search them, tick some and send them to Blender, rename them or export them as movies, USD camera paths or a shot list. Circled takes, notes and takes with trouble each have a filter.
- **Compare** puts two takes side by side or one over the other.
- **The big screen** is a second window for a TV or projector with only the picture and big text. M shows the take you are looking at there.
- Click the stage name at the top right for devices. You can give a camera to somebody, see who has a bad connection, and let in a phone that has no code yet.

Hover any icon to see its name and key. The hub saves a movie of every camera you move, whether somebody watches it or not. They are in `motionstage_takes` next to your .blend file.

## How it fits together

```
iPhone, iPad  <-- QUIC, one UDP port -->  hub  <-- loopback -->  Blender add-on
                                           ^
                                           +---- loopback ---->  hub page in a browser
```

| Folder | What is in it |
|---|---|
| `PROTOCOL.md` | Everything that goes over the wire |
| `hub/` | The hub, in Rust. It owns the stage, the camera rigs, takes, movies, pairing and video encoding. The hub page is in `hub/web` |
| `python/` | Python package for hosts and scripts, with the hub inside. `motionstage.check` tests an integration with a pretend phone |
| `cpp/` | The same for C++, in two files, for Unreal plugins and the Houdini HDK |
| `examples/tiny_host.py` | A host with no 3D software behind it |

The hub is a separate program. The add-on starts it and it exits when Blender does. A crash in one does not take the other down, and it saves the take you were recording.

The protocol only grows, so old and new versions work together. `PROTOCOL.md` has the rules.

## Packages

```bash
scripts/build_sdk.py        # the Python package and the C++ client, both with the hub inside
```

It writes to `dist/`, for the system you run it on. `docs/releasing.md` is the list for a release.

## Tests

You need uv, and CMake for the C++ client.

```bash
(cd hub && cargo test && cargo build --release)          # the others need this build
(cd cpp && cmake -B build && cmake --build build && MOTIONSTAGE_HUB=../hub/target/release/motionstage build/client_test)
(cd python && uv run --with pytest --with aioquic python -m pytest)
```

## Known limits

- The hub has only run on an Apple silicon Mac. The Windows and Linux encoder and discovery code passes its tests on a Mac, but nobody has tried it on those systems.
- The C++ client has only been compiled on a Mac, and nobody has put it in Unreal or Houdini yet.
- Marks and saved positions disappear when you stop the stage.
- Nobody has tried the app on a real iPhone, iPad or Wi-Fi network yet. It has run in the iOS 26.0 simulators against a real Blender.
- Timecode is the time of day on the computer. The app cannot read timecode from other gear.
- One hub takes one host.
- The hub page only opens on the computer the hub runs on, and it has only run in Chrome.
- A movie takes up to 1.3 MB a second at 1080p. Nothing cleans up old movies.

## License

Apache License 2.0, see `LICENSE`. You can use all of this for anything, paid work included, change it and pass it on. If you ship it or build on it, keep the copyright lines and pass on the `LICENSE` and `NOTICE` files.

The app is not part of this. It is Copyright 2026 Andrew Paxson, all rights reserved. The Blender add-on is under the GPL 3.0 or later.
