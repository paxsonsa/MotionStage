# Hub page design

This document describes how the hub page in `hub/web` is organized, for anyone who changes it. The [filming guide](filming.md#the-hub-page) explains how to use it.

The page is a single screen for a browser on the stage computer. The live picture fills most of it, with the takes of the current shot below. The controls depend on the state of the page:

| State | On screen |
|---|---|
| Live | Picture, camera values, next take, clock, Record, takes of this shot, cameras |
| No device paired | The live page with the pairing code over the picture. Record is an empty ring until a device moves a camera, and clicking it says what is missing |
| Recording | The live page with a red slate, a red frame and Stop |
| Take ended | A small card with Play, Circle and Note, which disappears by itself |
| Review, one take | The take's picture, film strip, note, Compare, Big screen, Send to DCC and a small live picture |
| Review, two takes | Both pictures side by side or as an overlay, one timeline and a small live picture |
| Review, all takes | Search, filters, all shots by day and a small live picture |
| Connection problems | What is wrong, how to fix it, which takes are affected and a chart for each device |
| Stage | Who operates which camera, the pairing code and the hub settings |
| Big screen | A second window with only the picture and large text |

## Live and review

Live has a black background and review a gray one, with a tab that says Review. No control in review starts a recording, except the R key, which returns to live first.

The small live picture stays visible in review. Clicking it returns to live. It turns red and shows a stop button while a recording is running, so you can review an old take during a new one.

## Keyboard

Space and the arrow keys work as in RV, a review player that is common in visual effects. Space plays, Left and Right move one frame, and Up plays backwards. `[` and `]` go to the previous and next take. In RV they set the in and out points. `{` and `}` go to the previous and next shot and open its circled take, or the last take if none is circled.

Every navigation key except reverse playback also has a button, and the button's tooltip shows the key.

## Icons and text

- Actions are icons with a tooltip that shows the name and the key. On touch screens, press and hold shows the tooltip.
- Each icon has one meaning everywhere.
- Actions that can interrupt or disconnect devices, such as Forget and Restart hub, also have a text label. So do warnings.
- Shot and take are shown like the boxes on a slate, `24B | 5`.
- Text uses the name of the connected DCC. When none is connected, it says "your 3D software".

## Rules

- The takes folder is set in the DCC, because takes are saved with the scene file. The page can open the folder but can't change it.
- Undo covers circling, renaming and removing takes. It does not cover sending a take to the DCC or removing a device.
- Restart hub is only shown when the host supports it. The page hides Restart hub and Stop hub during a recording.
- The hub only serves the page on its own computer.
