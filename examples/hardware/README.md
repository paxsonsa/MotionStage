# Motion bases, knobs and other hardware

This connects an Arduino to a stage, in both directions.

- **Scene to machine.** Pick an object, like a car. When it leans, climbs or hits a bump, the motion base does too.
- **Machine to scene.** Turn a knob and a value in the scene follows, like the steering of that car.

An Arduino cannot join a stage by itself. The connection is encrypted QUIC, and that is too much for a small chip. So a computer speaks for it over USB. That can be a Raspberry Pi next to the machine, or the computer your scene is on.

```
scene  <-->  hub  <-- network -->  bridge.py on a Pi  <-- USB -->  buck.ino  <-->  servos, knobs, stop switch
```

This has not run on a real board yet. The sketch compiles for an Uno and a Nano ESP32, and the tests run it on a computer with a pretend serial port. Start with the servos on your desk and nothing attached to them.

## Try it with nothing plugged in

You need Rust, [uv](https://docs.astral.sh/uv/), and this repository. `road.py` pretends to be 3D software with a car in it. It prints a link.

```bash
(cd hub && cargo build --release)
python3 examples/hardware/road.py
```

Give the link to the bridge in a second terminal. The quotes matter.

```bash
uv run --with "aioquic>=1.9.1" python examples/hardware/bridge.py "motionstage://..." --follow Car --front=-z --up y
```

Without a board it draws the three axes:

```
pitch [------------|--------]   roll [----------|----------]   heave [--------|------------]
```

## Wire the board

Open `buck/buck.ino` in the Arduino IDE and upload it. It needs no library. The pins are at the top of the file.

| Pin | Goes to |
|---|---|
| 9, 10, 11 | The signal wires of the servos for pitch, roll and heave |
| A0, A1 | The middle legs of two 10k knobs. Their outer legs go to ground and to the voltage your board runs on, 5 V on an Uno and 3.3 V on most newer ones |
| 2 | One side of the stop switch. The other side goes to ground |

Give the servos their own 5 V supply and connect its ground to the ground of the board. USB is too weak for three servos.

The stop switch has to be a normally closed one, so a broken wire counts as a stop. No switch yet? Put a wire from pin 2 to ground. Without it, the board thinks somebody pressed stop and does not move.

A plain ESP32 board needs other pins, because its memory uses 9 to 11. Try servos on 25, 26 and 27, knobs on 34 and 35, and the stop switch on 33. Nobody has compiled it for one yet.

## Run it on a Raspberry Pi

Use a 64-bit Raspberry Pi OS with Python 3.10 or newer.

```bash
git clone https://github.com/paxsonsa/MotionStage && cd MotionStage
python3 -m venv ~/stage && ~/stage/bin/pip install "aioquic>=1.9.1"
~/stage/bin/python examples/hardware/bridge.py "motionstage://..." --follow Car --port /dev/ttyACM0
```

You get the link from Copy link in Blender's MotionStage tab, or on the hub page when you click the stage name. You need it once. After that the hub knows the Pi and you can use the old link again, as long as the computer keeps its address.

The board is `/dev/ttyACM0` or `/dev/ttyUSB0` on a Pi and `/dev/cu.usbmodem` with a number on a Mac. The bridge does not run on Windows.

If the network or the hub goes away, the machine can stay where it is for up to 6 seconds. Then it goes back to the middle, slowly, and the bridge keeps trying to get back in. If somebody pulls the USB cable, it goes back to the middle too, as long as the board still has power. An Uno that only gets power over USB just stops, and the servos go limp or hold.

Two machines on one Pi work, but the second bridge needs its own pairing. Give it `--memory ~/second.json` and a fresh link.

## Follow something in Blender

Select the car, tick "Put on stage" in the MotionStage tab, and use its name for `--follow`. The machine follows when you play the scene, when you drag the car, and when somebody flies it with a phone. When the scene jumps, as it does at the end of a loop, only the lean follows and the heave starts again from the middle.

The bridge has to know which way the car points. In Blender most people build it facing -Y with Z up, and that is the default. For another one, use `--front` and `--up`. Write `--front=-z` with the equals sign.

- `--pitch 15 --roll 15 --heave 0.1` say how far the scene moves before the machine is at the end of its travel, in degrees and metres. Smaller numbers make it livelier.
- Heave only follows bumps. On a long hill it settles back to the middle, or the machine would sit at the top all the way up.
- If the machine goes the wrong way, make that axis negative in `TRAVEL` in the sketch.

To put a value on a knob, right-click it in Blender and choose "Put on MotionStage". Then add `--knob 0=Car/Steering`, with the name of the object and the name of the value. Nothing jumps when you start, because a knob does nothing until you turn it.

A knob cannot change an object that another device has, even while that device is on Hold. So you cannot pull focus with it on a camera that a phone operates.

## The same move for every take

Live, the machine runs 80 ms behind the scene. That gives late packets time to arrive. A longer gap on the Wi-Fi still shows. If you see that, raise `DELAY` in `bridge.py`.

When you play back a take in which somebody flew the object with a device, the bridge loads the whole move and then follows the clock of the stage. The first time you play a take, it follows live until the move is there. After that you get the same move every time, and late packets do not matter. If your machine is slow to react, `--lead 0.15` sends everything that many seconds earlier.

If an object only has its own animation, its motion is not in the take and the bridge follows it live.

## A bigger machine

`send` in `bridge.py` is the only place that knows what the machine understands. It gets three numbers from -1 to 1. Change it to talk to another controller. `Axes` turns the motion of an object into those numbers, so change that one if you have more axes.

Hardware can also fly things, like a camera head with encoders. Call `rig.grab` and `rig.engage`, then `pose` about 60 times a second. `_orbit` in `python/motionstage/device.py` is a short example.

## Before anybody sits on it

The sketch has a speed limit, a slow start, a stop switch, and it goes back to the middle a quarter of a second after the bridge or the USB cable goes quiet. That is enough for a model on your desk. It is not enough for a person.

A machine that carries somebody needs a stop button that cuts the power to the motors by itself, without this code, and end stops that hold when everything else fails. Have somebody who builds these for a living check it. Treat MotionStage as the thing that suggests where to go, and let the machine's own controller decide what is safe.

A servo jumps to the middle at full speed when the board starts. That is when you turn the power on, and on an Uno also when the bridge opens the port, because that restarts the board. The bridge keeps the port open while the hub is away, so it only happens once. If the stop switch is open, the jump waits until somebody closes it. Keep your hands away until the machine is level.
