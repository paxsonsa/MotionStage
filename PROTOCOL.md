# MotionStage Protocol 3 (MSP/3)

One hub, one shared document. A device needs one connection and one UDP port.

    phone / iPad ──QUIC──┐                      ┌──loopback TCP── Blender
    phone / iPad ──QUIC──┤  motionstage hub     ├──loopback TCP── Houdini, Maya, ...
    hub page ─WebSocket──┘  (state, rigs,       │
                             takes, encoder)    │

* The **hub** owns all state, rig maths, recording and video encoding.
* The **host** is the DCC. It publishes subjects, applies poses, renders views.
* **Devices** drive subjects, watch views and run the timeline. A phone is one. So is a Raspberry Pi
  with a knob on it, or a motion base that leans with a car in the scene.
* The **desk** is the hub page in a browser on the hub's computer. It watches, manages takes and
  decides who may join.

Everybody sends the same messages. The `role` in `hello` and the way they travel differ.

## Space

There is one coordinate system on the wire: **Y up, right handed, metres**,
cameras look down **-Z** with **+Y** up (the USD, ARKit and OpenGL convention).
Quaternions are **x y z w**. Devices send raw tracking poses. The host converts
to its own axes in one place. Nobody else converts anything.

## How messages travel

A control stream is a run of

    u32 length (big endian, counts kind + body) | u8 kind | body

| kind | body | direction | device | host |
|---|---|---|---|---|
| 1 | JSON message (UTF-8) | both | control stream | TCP |
| 2 | pose sample | both | datagram | TCP |
| 3 | encoded picture | hub to devices | one stream each | |
| 4 | raw pixels | host to hub | | TCP |

**Hosts** run on the same machine as the hub and use one plain TCP connection to a
loopback port. TCP and JSON are in every language's standard library, so a host
needs no packages.

**Devices** use one QUIC connection, ALPN `msp/3`:

* Control is one bidirectional stream that the device opens. It is the stream
  whose first message is `hello`. The hub ignores others.
* A datagram is `u8 kind | body`, always kind 2. Lost ones stay lost, since a newer
  pose is already on its way. The hub also takes kind 2 on the control stream from
  devices that cannot send datagrams.
* Every picture has its own stream from hub to device. A lost packet holds up that
  one picture. Control, poses and other cameras carry on.

The connection closes after 5 seconds without a word, 10 for a host, so send
`{"t":"ping","at":<your clock>}` every second. The answer is
`{"t":"pong","at":<same>,"now":<hub clock>}`, both in microseconds.

Allow the hub to open as many streams as it likes. At 30 pictures a second a limit
of 256 lasts 8 seconds if your QUIC library does not raise it for you.
Apple's does not, and it starts at 4096 at most, whatever you ask for. Set
`localMaxStreamsUnidirectional` on the connection's QUIC metadata once pictures
arrive. A device that runs out gets no more pictures and no error, while everything
else keeps working.

All binary integers and floats are big endian.

## Old and new versions together

Every integration ships its own hub, and phones update by themselves. So a new app has to work with
a hub from last year, and the other way round. These rules keep that possible:

* Ignore kinds, message types and JSON fields you do not know.
* Anything in the stage document can be missing. Have a sensible default for it.
* A call the other side does not know fails with the code `unknown`. Hide the feature or say that an
  update is needed, and carry on.
* `welcome.version` is the hub's version. `host.can` lists what the host can do. Ask those before you
  offer something new.
* Within MSP/3 we only add. We never remove or rename a field, a call or a code, and never change what
  one means or what unit it is in. Something new is optional, and leaving it out behaves like before.
* If we ever have to break one of these, that is MSP/4, and hubs that speak it keep accepting 3.

The app promises to work with every 3.x hub we have released, and we test it against all of them.

## Connecting

The first message is `hello`:

    {"t":"hello","msp":3,"role":"device","id":"<stable id>","name":"Sam's iPhone",
     "app":"MotionStage iOS 1.0","code":"482913"}

`role` is `device` or `host`. `id` is 8 to 64 letters, digits or dashes. Make one up the first time and
keep it, because the token below only works with it. Authenticate with one of

* `code`: the six digit pairing code the host shows,
* `token`: what a previous `welcome` gave you. Store it and you never pair again,
* `key`: the host key the hub printed at launch (hosts only).

A device with no code can say `"ask":true`. The hub then shows it on the hub page and sends
`{"t":"waiting"}` every second until somebody answers, for five minutes at most. Keep sending
`ping` meanwhile. A yes ends in a normal `welcome` with a `token`, a no in `denied`.

The hub answers `denied` and closes, or

    {"t":"welcome","client":"<id>","hub":"<hub id>","version":"3.0.0","token":"...","now":81234567,
     "rev":41,"stage":{...}}

`denied` is `{"t":"denied","code":"pairing|key|version|host_taken|bad_request","message":"..."}`.
It can also come later, with `pairing`, when somebody forgets the device on the hub page. Throw the
token away then and go back to asking for a code.

QUIC is always encrypted, with the hub's self-signed certificate. Its SHA-256
fingerprint is in the Bonjour TXT record (`fp`) and in the pairing QR code. Pin
it on first contact.

Bonjour type: `_motionstage._udp`. TXT: `v`, `id`, `fp`, `host` (the DCC name).

Pairing link (also the QR payload): `motionstage://<ip>:<port>?fp=<hex>&code=<digits>`

## The stage document

`welcome.stage` is the complete shared state. After that you get patches:

    {"t":"patch","rev":42,"ops":[[["subjects","cam1","channels","focal","value"],35.0],
                                 [["clients","abc"]]]}

An op is `[path, value]` to set or `[path]` to delete. Apply them in order and
your copy equals the hub's copy. There are no other state events. A call's
effects always arrive before its reply.

    {
      "name": "shot010.blend",
      "clock": 41234567,
      "slate": {"scene": 24, "shot": "B", "take": 4},
      "host": {"app": "Blender 4.5.3", "online": true, "can": ["pick", "bake"]} | null,
      "subjects": {
        "<id>": {
          "name": "Camera", "kind": "camera" | "light" | "object", "handle": 1,
          "aspect": 1.7778,
          "channels": {"focal": {"label": "Focal length", "value": 35, "min": 8,
                                 "max": 300, "unit": "mm", "marks": {"1": 35.0}}},
          "marks": {"<id>": {"name": "Wide"}},
          "focus": {"mode": "manual" | "auto" | "track" | "off", "target": "Ana", "at": [0.4, 0.5]}
        }
      },
      "clients": {"<id>": {"name": "...", "app": "...", "role": "device", "online": true}},
      "rigs": {
        "<subject id>": {
          "operator": "<client id>" | null, "engaged": true, "asking": "<client id>" | null,
          "scale": 1.0, "steady": 0.25,
          "lock": {"pan": false, "tilt": false, "roll": false,
                   "truck": false, "boom": false, "dolly": false}
        }
      },
      "views": {"<subject id>": {"height": 720, "fps": 30, "viewers": 2}},
      "motion": {"<subject id>": 1},
      "timeline": {"state": "stopped" | "playing" | "recording", "frame": 1.0, "at": 0,
                   "fps": 24, "start": 1, "end": 250, "loop": true, "autocut": false, "take": null},
      "takes": {"<id>": {"number": 3, "name": "24B_T03", "scene": 24, "shot": "B",
                         "subjects": ["<id>"], "start": 1, "frames": 120, "fps": 24, "rating": 0,
                         "created": 1766440000, "tc": 51723.4, "flag": "Link lost at 287",
                         "note": "Hold longer on the door", "sent": false,
                         "holes": [{"subject": "<id>", "frame": 287, "why": "link" | "motion" | "tracking", "who": "..."}],
                         "cameras": ["<id>"], "films": ["<id>"], "focal": 35, "fstop": 2.8}},
      "titles": {"24B": "The stranger at the gate"},
      "room": {"subject": "<id>" | null, "take": null, "angle": null, "other": null, "shift": 0,
               "t": 0, "at": 0, "speed": 1}
    }

Well-known camera channels: `focal` (mm), `focus` (m, along the view axis),
`fstop`, `sensor` (mm, width). Hosts may publish any other float as a channel and
devices show it as a control.

The timeline is a clock, not a stream of frame numbers. While it runs, the
current frame is `frame + (now - at) / 1e6 * fps` in hub time. Hub time comes
from `ping`: `{"t":"ping","at":X}` returns `{"t":"pong","at":X,"now":<hub us>}`.

`clock` is the local time of day at hub time 0, in microseconds. Timecode is
`(clock + now) / 1e6` seconds after midnight. A take's `tc` is the timecode of its first
frame, in seconds.

A channel's `marks` are values worth coming back to. A subject's `marks` are saved
positions. `focus.at` is where in the picture the focus is, from 0 to 1 from the top left,
and the host keeps it up to date while it follows something. `flag` says what went wrong
during a take, and is empty when nothing did. `holes` has every place where motion is missing,
counted in frames from the start of the take. `sent` is true once the take is keyframes in the
DCC. `films` lists the cameras that have a movie.

`motion` counts the devices that follow every movement of a subject. A host sends a pose every
time such a subject moves. About ten a second is enough for the others.

`room` is what the big screen shows: a live `subject`, or a `take` with one of its cameras as
`angle`. `other` is a second take beside it that starts `shift` seconds later. Its clock works like
the timeline's, in seconds: `t + (now - at) / 1e6 * speed`.

## Calls

    {"t":"call","id":7,"m":"rig.grab","p":{"subject":"cam1"}}
    {"t":"ret","id":7,"ok":true,"r":{}}
    {"t":"ret","id":7,"ok":false,"code":"busy","message":"Sam's iPad is operating Camera"}

Leave out `id` and you get no reply. Use that for dials and sticks.

While a device operates a subject, other devices cannot change its values, its focus or the marks on
those values, and cannot send it to a saved position. They get `busy`. Saving and dropping positions
works for everybody.

| method | params | notes |
|---|---|---|
| `rig.grab` | subject | become operator. Starts held, call `rig.engage` to go live |
| `rig.release` | | whoever asked for it takes over |
| `rig.ask` | subject | ask the operator for control. Shows up as `asking` |
| `rig.answer` | give | the operator hands over, or keeps it |
| `rig.engage` | on | off holds the subject still while you reposition |
| `rig.config` | scale, steady, lock | any subset. Never makes the subject jump |
| `rig.drive` | move [x,y,z], turn | stick input: m/s in the subject's heading, deg/s |
| `rig.home` | | back to where the subject was when grabbed |
| `mark.set` `mark.go` `mark.drop` | subject, name / id | saved positions |
| `channel.set` | subject, channel, value | turning `focus` by hand ends auto focus |
| `channel.go` | subject, channel, value, time | travel there in `time` seconds. The hub does the moving |
| `channel.mark` | subject, channel, value | mark a value, or the current one. Returns its id |
| `channel.unmark` | subject, channel, id | |
| `focus.set` | subject, mode | anything but `manual` needs a host that can `focus` |
| `slate.set` | scene, shot, take | names the next take |
| `view.open` `view.close` | subject, height, fps | start or stop receiving video and where that camera is |
| `view.key` | subject | ask for a keyframe |
| `motion.open` `motion.close` | subject | every movement of a subject as pose samples, without pictures. Returns its `handle`. Not for hosts, they get these poses anyway |
| `timeline.play` `timeline.pause` `timeline.seek` | frame | |
| `timeline.set` | fps, start, end, loop, autocut | `autocut` stops recording at the end |
| `take.record` `take.cut` | | cut returns the take |
| `take.play` | take | review. Holds the rigs it replays |
| `take.close` | | end the review and put everything back where it was |
| `take.flag` | why | note a problem on the take being recorded |
| `take.thumb` | take | returns {picture}, one keyframe in base64 laid out like kind 3, or null |
| `take.edit` | take, name, rating, note, scene, shot, number | `taken` if that slate exists. The host can also set `sent` |
| `take.drop` `take.restore` `take.get` | take | drop moves the files to a trash folder, restore brings them back. Get returns the full take |
| `host.*` | anything | forwarded to the host, and its reply is forwarded back |

Host only: `stage.publish` {name, app, can, subjects, timeline, takes_dir},
`subject.put` {id, subject}, `subject.drop` {id}.

Host and desk only:

| method | params | notes |
|---|---|---|
| `hub.pairing` | | code, address, port, link and QR code |
| `hub.forget` | device | everybody if you leave `device` out |
| `hub.set` | name, open, picture | `open` lets anyone join. `picture` is the limit for devices, 0 full, 1 540p, 2 360p |
| `hub.small` | device, on | the smallest picture for one device |
| `hub.signals` | | half an hour of round trip, loss and pictures per device, one number a second, -1 while away |
| `hub.reveal` | | opens the takes folder |
| `hub.restart` `hub.stop` | | restart needs a host with `restart` in `can` |
| `join.answer` | device, yes, subject | lets in a device that asks, with a camera if you name one |
| `take.export` | takes, what | `movie`, `path` (USD) or `list` (CSV). Returns {folder, files} once they are written |

Desk only: `rig.give` {subject, device}, or no device to take the camera away. `room.show` changes
any part of `room`. `shot.title` {shot, title}.

Standard `host.*` methods: `host.pick` {subject, u, v} returns {hit, depth, name}.
`host.track` {subject, u, v} keeps focus on whatever is there. `host.bake` {take}
turns a take into keyframes. `host.camera` {from} adds a camera. `host.restart` asks the host to
stop the hub and start it again with the same `--port`. The host lists the ones it supports in `host.can`. A host with `focus` in `can` follows people in
`auto` and leaves nothing blurred in `off`.

## Pose sample (kind 2, 44 bytes)

    u16 handle | u16 flags | u32 seq | u64 t | f32 x y z | f32 qx qy qz qw

Device to hub: `handle` 0, `t` is the device clock in microseconds. Hub to host:
the subject's `handle`, `t` copied from the device sample that caused it. Host to
hub: a subject moved in the DCC. Drop samples whose `seq` is not newer than the last one with the
same `handle`.

Hub to device, there are two kinds. For a camera you are viewing you get its place a few times a
second, with `t` 0. For a subject you follow with `motion.open` you get every movement, whoever made
it, and `t` is the hub time it happened. While it stands still you get the same place about once a
second, in case the last one was lost. If you lose the connection, call `motion.open` again. Do the
same when the subject leaves the stage and comes back. It has a new `handle` then.

A machine should not use the newest sample right away. Stay a little behind hub time and go in a
straight line between the two samples around that moment. A packet that is less late than that does
not show. Skip a sample whose `t` is not after the one before. That happens when a stick and a phone
move the subject together.

While a take plays and `take.get` has poses for that subject, you have the whole move and the timeline
has the clock, so you do not need the samples. A subject that only has its own animation has no poses
in the take, so keep using the samples for it. `examples/hardware/bridge.py` does all of this and stays
80 ms behind.

## Picture (kind 3)

One stream, then the hub closes it:

    u8 kind | u32 seq | u16 handle | u8 codec (0 = H.264) | u8 flags (bit 0 keyframe) |
    u16 w | u16 h | u64 t | NAL units

NAL units have four byte length prefixes. Keyframes start with SPS and PPS. `t` is
the `t` of the pose the picture was rendered with, so the operator's device gets true
motion-to-picture latency from its own clock.

Streams can finish out of order. `seq` counts up by one per picture for each handle.
Decode pictures in that order, and jump ahead whenever a keyframe arrives. Throw away
a stream the hub resets. That picture was late, and a keyframe follows.

When a link fills up the hub lowers the bitrate and skips pictures before encoding them,
so nothing it has sent goes to waste. The bitrate climbs back when the link recovers. If
others watch the same view on a better link, the slow viewer is left behind and picks up
again at a keyframe. There are no routine keyframes.

## The hub page

The hub serves a web page on loopback, on the same port number as the device port if that is free.
The hub prints its address at launch as `page`. The part after `#` is a key, which stays the same
between launches. Requests from other sites and other host names are refused.

The page opens a WebSocket at `/link` and says `hello` with `role` `desk` and the `key`. Text
messages are JSON as above. Binary messages are a kind byte and a body, as on the other links, and
only pictures use them. The desk has an encoder of its own, so what it watches never changes what a
device gets.

After `welcome` the desk also hears

    {"t":"desk","devices":{"<id>":{"name","app","online","paired","watch","signal":[ms, % lost, pictures],
     "weak","small"}},"asks":{"<id>":"<name>"},"host_ms":..,"pairing":{...},"own_name":..,"open":false,
     "picture":0,"folder":"...","free":<bytes>}
    {"t":"bye","again":true}

`weak` is the hub time at which a device started having trouble, or null. `bye` comes before the
hub stops, and `again` says a new one is on its way.

`GET /pic/<take>` is the picture of a take, laid out like kind 3. `GET /film/<take>/<n>` is the movie
of camera `n` in `films`, counted from 0. Ask for it with a `Range`. Both want `Authorization: Bearer <key>`.

## Raw pixels (kind 4)

    u16 handle | u8 format (0 RGBA, 1 BGRA) | u8 flags (bit 0 bottom row first) | u16 w | u16 h | u64 t | w*h*4 bytes

The host sends these for every entry in `views` and lets the hub do the encoding. While a take is
recorded, `views` also has the cameras that are being filmed, whether somebody watches them or not.

## Take files

`<takes_dir>/take_<number>_<id>.mstake` is plain JSON, one value per timeline frame:

    {"msp":3,"id":"...","name":"24B_T03","scene":24,"shot":"B","tc":51723.4,"fps":24,"start":1,"frames":120,
     "subjects":{"cam1":{"name":"Camera","kind":"camera",
        "pose":[[x,y,z,qx,qy,qz,qw],...],"channels":{"focal":[35,...]}}}}

A subject without `pose` did not move under a device. Only its values are in the take, so
leave its own animation alone. The take's picture is next to it, in a `.pic` file.

Every camera of a take also has a movie, named like the take file with `_1.mp4`, `_2.mp4` and so on, H.264 with a keyframe twice a second. Frame
40 of the take is frame 40 of the movie. The hub skips a picture when the encoder falls behind, and
the one before stays up. `shots.json` has the shot titles. Dropped takes are in `trash`, exports in
`exports`.
