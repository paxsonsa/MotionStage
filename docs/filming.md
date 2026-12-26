# Filming with MotionStage

This guide explains how to use the MotionStage app for iPhone and iPad and the hub page, a web page for monitoring cameras and reviewing takes. The app is not on the App Store yet.

Some features, such as tap to focus and keyframes, need support from the plugin in your 3D software (DCC). The app hides features that the plugin doesn't support. The Blender add-on supports everything in this guide.

## Connecting

1. Start the stage in your DCC. This starts the hub, the server that connects your devices to the scene. In Blender, open the MotionStage tab in the 3D view's sidebar and click **Start stage**. The plugin shows a pairing code and a QR code.
2. Open the app. The phone or tablet has to be on the same network as the computer.
3. Tap **Scan pairing code** and scan the QR code, or tap the stage under **Stages nearby** and type the six digits.

If you can't see the code, tap the stage and wait. Someone at the computer can accept the device on the hub page. You pair each device once per computer. After that, tapping the stage connects it.

The app takes the first free camera, and the camera follows you as soon as tracking starts. Look around slowly at the beginning so the device can find its position.

## Moving the camera

The camera follows the position and rotation of the device, so you move it by walking and turning.

Use **Hold** when you run out of space in the room. Tap it to freeze the camera, walk back, and tap **Release** to continue from the same camera position. You can also press and hold the button while you walk back, and let go to continue.

![Move forward, hold the camera while you walk back, then release it and continue](images/hold.svg)

The **Motion** panel changes how your movement is applied:

| Control | What it does |
|---|---|
| Scale | Multiplies your movement. At 10×, one metre in the room is ten metres in the scene |
| Smoothing | Removes hand shake |
| Lock | Turns off single movements: pan, tilt, roll, truck (sideways), dolly (forward and back) or boom (up and down) |
| Thumbsticks | Adds on-screen sticks for travelling further than you can walk |
| Back to start | Returns the camera to where it was when you took it |
| This device moves | Moves another object on the stage instead of the camera |

A saved position stores the position, rotation, focus, lens and iris of the camera. On an iPad saved positions are in the Motion panel, and on an iPhone in the camera list. Saved positions and the marks on wheels are lost when you stop the stage.

**This device moves** appears when the stage has something other than cameras. In Blender, select an object and tick the checkbox with its name in the MotionStage tab, for example **Put Car on stage**. To control a value with a wheel, right-click it in Blender and choose **Put on MotionStage**.

## Focus, lens and iris

The wheels on the left edge control camera settings. Up to two are visible, and Focus and Lens are the defaults.

- Drag a wheel to turn it. Slide your thumb toward the middle of the screen for finer control.
- Tap a wheel to show its numbers, then tap a number to go to that value.
- Tap **Focus**, **Lens** or **Iris** at the top of the screen to show or hide its wheel.
- Tap the wheel's name to open its menu. There you can choose what the wheel controls: a camera setting, scale, smoothing, or a value from the scene such as a light's brightness.

**Marks** save a value on a wheel. Press **Mark** next to the value to add a flag, and tap the flag to return to that value. **Time to reach a mark** in the wheel's menu sets how long this takes. You can use marks while recording, for example to pull focus between two actors.

You can also set the focus without turning the wheel. Tap the picture, or use the focus wheel's menu:

| Action | Result |
|---|---|
| Tap | Focuses on that point |
| Double tap | Tracks what is there and keeps it in focus |
| Auto, in the focus wheel's menu | Keeps focus on people |
| Off, in the focus wheel's menu | Turns depth of field off |

Turning the focus wheel ends auto focus and tracking.

## Recording

The red button starts a take. The scene goes to its first frame and plays, and the hub records every camera and object that a device is moving. If you start the recording on the hub page or in Blender, it begins at the current frame instead. Any device can stop the take.

After a take, the app offers to play it or to circle it, which marks it as a good take. If tracking or the connection failed during the take, the app shows the frame where it happened.

![A take is saved as a motion file and a movie per camera. You can play it back, turn it into keyframes or export it](images/take.svg)

The Blender add-on turns each take into keyframes when the recording stops. Earlier takes stay available. To use one, press and hold it on the **Takes** page and choose **Key onto the timeline**. The same menu has **Rename** and **Remove**. **Remove** moves the take to a `trash` folder in the takes folder without asking for confirmation.

Tap the timecode to open the slate. There you set the scene, shot and take number for the next take, and the frame rate. You can also play the scene from there without recording.

## Monitoring

The **Monitor** panel has focus peaking, false color, zebra, framing guides and frame lines. These only affect your screen.

The panel also sets the resolution of the live picture. This changes the picture for everyone who watches the same camera. Movies are recorded at the same resolution, or at 720p if the live picture is smaller.

## Working with several devices

Each camera has one operator. Tap a camera to take it if it is free, or to watch it if someone else has it. **Ask for control** sends the operator a request to hand it over.

On an iPhone, tap the camera letter to open the camera list. An iPad shows all cameras along the bottom, and **Cameras** shows them larger.

If a device loses its connection, the hub keeps its camera reserved for ten seconds and a recording continues.

## The hub page

The hub page opens in a browser on the computer that runs the stage. In Blender, click **Hub page** in the MotionStage tab. It shows the live cameras and every take, and it manages devices.

![The live view with the takes of the current shot below and the cameras on the right](images/hub-live.jpg)

*Live, showing the [coast road example scene](https://github.com/paxsonsa/motionstage-blender#example-scene) from Blender.*

**Live** has a black background. Click a camera to see it, and press R to record. **Review** has a gray background and plays takes. Click a take to open it, and click the small live picture in the corner to go back.

| Key | Action |
|---|---|
| R | Start or stop recording. From review it goes to live first |
| Space | Play or pause |
| Left, Right | Previous or next frame |
| `[` `]` | Previous or next take |
| `{` `}` | Previous or next shot |
| D | All takes |
| M | Show the current take on the big screen, a second window for a TV or projector |

Hover over any icon to see its name and shortcut.

![All takes, grouped by shot](images/hub-takes.jpg)

*All takes of the coast road scene, grouped by shot.*

In the list of all takes you can search, filter and select takes, send them to the DCC as keyframes, and export movies, USD camera paths or a CSV shot list. **Compare** plays two takes side by side or as an overlay. For a TV or projector, click the stage name at the top right, then the **Hub settings** icon, then **Open the big screen**. This opens a second window with only the picture.

Click the stage name at the top right to see the connected devices. There you can assign cameras, check connection quality, accept new devices and remove old ones.

## Files

With the Blender add-on, takes and movies are saved in a `motionstage_takes` folder next to the .blend file. The hub records a movie of every camera that a device moves. A 1080p movie at 24 frames a second takes about 1.3 MB per second. Movies are not deleted automatically. Exports from the hub page are saved in an `exports` folder inside the takes folder.
