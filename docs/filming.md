# Filming with MotionStage

This is about the app and the hub page. The app is for iPhone and iPad. It is a separate product and not in the App Store yet. The hub page comes with the hub and opens in a browser on the computer your scene is on. It has only run in Chrome so far. The devices in the pictures below are scripts.

## The app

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

![The live picture of a red car on a coast road, with the takes of this shot and three cameras below it](images/hub-live.jpg)

Click Hub page in Blender's MotionStage tab and a browser opens with the live picture, every take you have and the hub's settings. Use it as a monitor, or as the place to go through takes at the end of the day.

- **Live** is black. The row below has the takes of this shot, and the cameras on the right. Click a camera to see it. R records.
- **Review** is gray. Click any take to play it, and the small live picture in the corner takes you back. Space plays, the arrow keys go frame by frame, `[` and `]` go to the take before and after, `{` and `}` to the shot before and after.
- The grid button, or D, shows all takes by day and shot. Search them, tick some and send them to Blender, rename them or export them as movies, USD camera paths or a shot list. Circled takes, notes and takes with trouble each have a filter.
- **Compare** puts two takes side by side or one over the other.
- **The big screen** is a second window for a TV or projector with only the picture and big text. M shows the take you are looking at there.
- Click the stage name at the top right for devices. You can give a camera to somebody, see who has a bad connection, and let in a phone that has no code yet.

Hover any icon to see its name and key. The hub saves a movie of every camera you move, whether somebody watches it or not. They are in `motionstage_takes` next to your .blend file.

![All takes of the day, sorted by shot](images/hub-takes.jpg)
