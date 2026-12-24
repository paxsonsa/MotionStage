# How the hub page is designed

The page in `hub/web` is one screen in a browser on the stage computer. The live picture fills it and the takes of the current shot sit below. It does four jobs and only shows the controls for the one you are doing. The way to all takes is a square grid button that always sits first in the row of takes and is as tall as they are.

| Moment | On screen |
|---|---|
| Live | picture, camera values, next take, clock, Record, this shot's takes, the cameras |
| Nothing connected | the live page as it always is, with the pairing code on a panel over the picture. Record is an empty ring until a device moves a camera |
| Recording | the same with a red block and red frame, Stop |
| A take ended | a small card with Play, Circle and Note that leaves by itself |
| Review, one take | its picture in a white frame, film strip, note, Compare, Big screen, Send to Blender, the small live picture |
| Review, two takes | both pictures side by side or one over the other, one timeline, the small live picture |
| Review, all takes | search, filters, every shot by day, the small live picture |
| Trouble | what is wrong, what to do, the takes it hurt, a chart of every device |
| Stage | who moves which camera, the pairing code, hub settings behind a button |
| Big screen | a second window with only the picture and big text |

Live is black. Review is gray, with a white tab that says Review, and nothing in it starts a recording. The small live picture in the corner is the way back. When somebody records, that corner turns red and gets a stop button, so you can keep looking at an old take while a new one is made. R goes back to live and starts recording.

The playback keys follow RV. Space plays, left and right go one frame, up plays backwards. `[` and `]` go to the take before and after, which is where we differ, because RV uses them for in and out points. `{` and `}` go to the shot before and after and open its circled take, or its last take if none is circled.

The navigation keys have buttons too, except playing backwards. Frame buttons sit beside play, arrows beside the picture name the take they open, and two small arrows above the takes name the shots. Hover one of these to see its key.

Actions are icons. Pointing at one shows its name and key, and holding it does the same on a touch screen. One icon means one thing everywhere. Names, numbers, times and notes stay as text. A word stays next to an icon where a press has consequences or where something is wrong, like Forget, Restart hub or "link lost". Live and Review stay as words too. A shot and take look like the boxes on a slate, `24B | 5`.

The general word is DCC. Wherever the hub knows which one is connected it uses the name, so the send button says "Blender" or "Houdini".

A few things to know:

- The takes folder opens in Finder. You choose it in the 3D software, because the takes belong to its file.
- Undo covers circling, renaming and removing takes. Sending a take to Blender and forgetting a device have no undo here. Blender's own undo takes care of the first.
- Restart hub only shows when the 3D software can start the hub again. Stop hub is always there.
- The page only opens on the computer the hub runs on.
