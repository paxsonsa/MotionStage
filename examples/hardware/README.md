# Connecting hardware

This example connects an Arduino to MotionStage in both directions:

- A motion base with three servos follows an object in the scene, such as a car. It copies the object's pitch, roll and heave (movement up and down).
- Two knobs control values in the scene, such as the car's steering.

An Arduino doesn't have the resources for an encrypted QUIC connection, so `bridge.py` connects it to the hub over USB. The bridge runs on a Raspberry Pi next to the motion base, or on the computer with the DCC.

![Object motion goes from the DCC through the hub and the bridge to the Arduino. Knob values go the other way](../../docs/images/hardware.svg)

> **Warning:** This example is for small desktop models. Test it with nothing attached to the servos first, and read [Safety](#safety) before you build anything larger.

| File | Contents |
|---|---|
| `bridge.py` | Connects the hub to the Arduino |
| `buck/buck.ino` | The Arduino sketch. A buck is a model or seat that is mounted on a motion base |
| `road.py` | An example host with a car on a bumpy road |

## Trying it without hardware

You need Python 3.9 or newer, [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/). Clone the [MotionStage repository](https://github.com/paxsonsa/MotionStage) and run all commands in its top folder. Build the hub and start the example host, which prints a pairing link:

```bash
(cd hub && cargo build --release)
python3 examples/hardware/road.py
```

Start the bridge with that link in a second terminal. Keep the quotes around the link.

```bash
uv run --python ">=3.10" --with "aioquic>=1.9.1" python examples/hardware/bridge.py \
    "motionstage://..." --follow Car --front=-z --up y
```

Without a board, the bridge shows the three axes in the terminal:

```
pitch [------------|--------]   roll [----------|----------]   heave [--------|------------]
```

## Wiring

![Three servos on pins 9, 10 and 11 with their own 5 V supply, two knobs on A0 and A1, and a stop switch on pin 2](../../docs/images/wiring.svg)

| Pin | Connection |
|---|---|
| 9, 10, 11 | Signal wires of the servos for pitch, roll and heave |
| A0, A1 | Middle legs of two 10k potentiometers. The outer legs go to ground and to the board's logic voltage |
| 2 | Stop switch. The other side goes to ground |

- **Logic voltage.** The diagram shows a 5 V board such as the Uno. Many newer boards, including the Nano ESP32, use 3.3 V. On those, connect the knobs to the 3.3 V pin. 5 V on an analog pin can destroy the board.
- **Servo power.** Give the servos their own 5 V supply and connect its ground to the board's ground. Don't connect the supply's 5 V to the board's 5V pin. USB can't power three servos.
- **Stop switch.** Use a normally closed switch, so that a broken wire also stops the motion base. To test without a switch, connect pin 2 to ground. The servos don't move while pin 2 is open.
- **ESP32.** Plain ESP32 boards use pins 9 to 11 for memory. Use 25, 26 and 27 for the servos, 34 and 35 for the knobs and 33 for the stop switch.

Set the pins at the top of `buck/buck.ino`, then upload it with the Arduino IDE. It needs no libraries and compiles for the Uno and the Nano ESP32.

## Safety

The sketch limits the speed, starts slowly, reads the stop switch and returns to the middle when it stops receiving data. These protections are only sufficient for a small model.

- **Startup.** Servos jump to the middle at full speed when the board starts. This happens when you turn on the power and, on an Uno, when the bridge opens the serial port. If the stop switch is open, they jump when it closes. Keep clear until the motion base is level.
- **Machines that carry people.** These need an emergency stop that cuts motor power without relying on this software, and mechanical end stops. Have a qualified person check the motion base. MotionStage should only send target positions, and the motion base's own controller has to enforce the safety limits.

## Running the bridge on a Raspberry Pi

Use a 64-bit Raspberry Pi OS with Python 3.10 or newer.

```bash
git clone https://github.com/paxsonsa/MotionStage && cd MotionStage
python3 -m venv ~/stage && ~/stage/bin/pip install "aioquic>=1.9.1"
~/stage/bin/python examples/hardware/bridge.py \
    "motionstage://..." --follow Car --port /dev/ttyACM0
```

To get the link in Blender, click **Copy link** in the MotionStage tab. If a device is already connected, open **Add a device** in the tab first. On the hub page, click the stage name and then the copy icon next to the code. The bridge pairs once and can use the same link afterwards, as long as the computer's address doesn't change.

The board's port is `/dev/ttyACM0` or `/dev/ttyUSB0` on a Raspberry Pi, and `/dev/cu.usbmodem` followed by a number on a Mac. The bridge does not run on Windows.

To run two motion bases from one Pi, start a second bridge with its own `--port` and with `--memory ~/second.json`, the file that stores its pairing. Copy the link again for the second bridge, because the pairing code changes when the stage restarts.

## Choosing what to follow

In Blender, select the object and tick the checkbox with its name in the MotionStage tab, for example **Put Car on stage**. Pass the same name to `--follow`. The motion base follows it when the scene plays, when you move it by hand, and when a device moves it.

| Option | Purpose |
|---|---|
| `--front`, `--up` | Which axes of the object point forward and up. The default is `-y` and `z`, which is common in Blender. Use lower case letters, and write negative axes with an equals sign, like `--front=-z` |
| `--pitch 15 --roll 15 --heave 0.1` | How far the object moves before the motion base reaches the end of its travel, in degrees and metres. Smaller numbers give stronger motion |
| `--lead 0.15` | Sends positions this many seconds earlier while a take plays back, for machines that react slowly. The default is 0 |

Heave follows bumps but not long climbs, so the motion base returns to the middle on a hill. If an axis moves the wrong way, make its value in `TRAVEL` negative in the sketch.

## Controlling values with a knob

In Blender, right-click a value and choose **Put on MotionStage**. Then pass the object and the value to the bridge, for example `--knob 0=Car/Steering`. Knob 0 is the one on pin A0 and knob 1 is the one on A1. Repeat the option for the second knob.

A knob has no effect until you turn it, so values don't jump when the bridge starts. It can't change an object that another device is operating, for example the focus of a camera that is controlled from a phone.

## Timing

During live motion the motion base runs 80 ms behind the scene, which hides packets that arrive late. If the motion still stutters on your network, increase `DELAY` in `bridge.py`.

When you play back a take, the bridge loads the complete motion and follows the stage's clock, so the motion base makes the same move every time. The first playback follows the live samples until the motion has loaded. Objects that only have their own animation are always followed live, because their motion isn't stored in the take.

## When a connection fails

| Failure | What happens |
|---|---|
| Network or hub | The motion base holds its position for up to 6 seconds, then returns slowly to the middle. The bridge reconnects by itself |
| Bridge stops, or USB cable unplugged with the board still powered | The motion base returns slowly to the middle |
| USB cable, with the board powered over USB | The board turns off and the servos lose their signal. Depending on the servo they hold or go limp, so the motion base can drop |
| Stop switch opens | The motion base stays where it is. When the switch closes again, the motion base moves slowly to the object's current position without any further action |

## Adapting it to other machines

`send` in `bridge.py` is the only function that depends on the motion base. It receives three numbers from -1 to 1. Change it to support another controller. To add axes, change `Axes`, which converts the object's motion into those numbers.

Hardware can also move things in the scene, for example a camera head with encoders. Call `rig.grab` and `rig.engage`, then `pose` about 60 times a second. `_orbit` in `python/motionstage/device.py` shows how.

## Status

The example is experimental. The automated tests run the sketch on a computer with a simulated serial port. It has not been tested on physical hardware.
