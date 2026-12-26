# MotionStage Protocol 3 (MSP/3)

MSP/3 connects 3D software (a DCC), a hub and any number of devices. The hub owns the shared state. Everything that connects to the hub is a client and has one of three roles. All clients use the same JSON messages. The transport, the binary messages and some of the calls depend on the role.

![Phones, tablets and hardware connect to the hub over the network. The hub, the DCC and the hub page run on one computer](docs/images/overview.svg)

| Role | What it is | Transport |
|---|---|---|
| hub | The server. Owns the state, applies smoothing and scale, records takes and encodes video | |
| `host` | The plugin in the DCC. Publishes the scene, applies poses and renders views | TCP on loopback |
| `device` | A phone, tablet, controller or motion base | QUIC |
| `desk` | The hub page, in a browser on the hub's computer | WebSocket on loopback |

## Contents

- [Conventions](#conventions)
- [Transport](#transport)
- [Compatibility](#compatibility)
- [Connecting](#connecting)
- [The stage document](#the-stage-document)
- [Calls](#calls)
- [Poses](#poses)
- [Pictures](#pictures)
- [Raw pixels](#raw-pixels)
- [The hub page](#the-hub-page)
- [Take files](#take-files)

## Conventions

Space on the wire is **right handed with Y up, in metres**. Cameras look down **-Z** with **+Y** up, as in USD, ARKit and OpenGL. Quaternions are in the order **x y z w**. Devices send raw tracking poses. Only the host converts to the axes of its DCC.

Binary integers and floats are big endian. Times are in microseconds unless a field says otherwise.

## Transport

### Framing

The control stream and the host's TCP connection carry a sequence of frames:

    u32 length (counts kind + body) | u8 kind | body

| kind | body | direction | device | host |
|---|---|---|---|---|
| 1 | JSON message (UTF-8) | both | control stream | TCP |
| 2 | pose sample | both | datagram | TCP |
| 3 | encoded picture | hub to device | one stream each | |
| 4 | raw pixels | host to hub | | TCP |

### Hosts

A host runs on the same computer as the hub and uses one TCP connection to a loopback port.

### Devices

A device uses one QUIC connection with the ALPN `msp/3`.

![One QUIC connection with a control stream, datagrams for poses, and one stream per picture](docs/images/connection.svg)

- **Control** is one bidirectional stream, opened by the device. The hub recognizes the control stream by its first message, `hello`, so it can have any stream ID. The hub ignores other streams from the device.
- **Poses** are datagrams of the form `u8 kind | body` with kind 2. Lost datagrams are not sent again. A device that can't send datagrams can send poses on the control stream.
- **Pictures** are the encoded video frames. Each one has its own stream from the hub to the device, so a lost packet only delays the picture it belongs to. This document says "picture" because "frame" means a message on the wire or a frame of the timeline.

The device has to allow the hub to open an unlimited number of streams. Many QUIC libraries set a limit, and some don't raise it by themselves. At 30 pictures a second, a limit of 256 lasts 8 seconds. When a device runs out of streams, pictures stop without an error while the rest of the connection keeps working.

> With Apple's Network framework, the limit starts at 4096 at most and is not raised. Set `localMaxStreamsUnidirectional` on the connection's QUIC metadata after pictures start to arrive.

### Keepalive and clock

Send `{"t":"ping","at":<your clock>}` every second. The hub answers `{"t":"pong","at":<same>,"now":<hub clock>}`. The hub closes a connection after 5 seconds without a message on the control stream, or 10 seconds for a host. Poses sent as datagrams do not count. A device that reconnects with the same `id` within 10 seconds still operates its subject.

The `pong` also gives a client the offset between its own clock and hub time, which the timeline and poses use.

## Compatibility

Plugins include their own hub, and apps update separately. A new app has to work with an old hub, and an old app with a new hub. These rules make that possible:

- Ignore message kinds, message types and JSON fields you don't know.
- Any field in the stage document can be missing. Use a sensible default.
- A call the other side doesn't know fails with the code `unknown`. Hide the feature or tell the user to update.
- `welcome.version` is the hub's version, and `host.can` lists the host's features. Check them before offering a feature.
- Within MSP/3, fields, calls and codes are only added. They are never removed or renamed, and their meaning and units don't change. New fields are optional, and leaving one out keeps the old behaviour.
- A change that breaks these rules requires MSP/4. Hubs that support MSP/4 will continue to accept MSP/3.

## Connecting

![Connecting with a code, by asking on the hub page, and with a token](docs/images/pairing.svg)

### Finding a hub

Hubs announce themselves with Bonjour as `_motionstage._udp`. The TXT record has `v`, `id`, `fp` (certificate fingerprint) and `host` (name of the DCC).

A pairing link holds the address, the port, the fingerprint and the pairing code. It is also the content of the QR code:

    motionstage://<ip>:<port>?fp=<hex>&code=<digits>

QUIC connections are encrypted with a self-signed certificate. `fp` is its SHA-256 fingerprint. Verify it on the first connection and pin it.

### hello

The first message is `hello`:

    {"t":"hello","msp":3,"role":"device","id":"<stable id>","name":"Sam's iPhone",
     "app":"MotionStage iOS 1.0","code":"482913"}

`role` is `device` or `host`. `id` is 8 to 64 letters, digits or dashes. Generate it once and keep it, because tokens are bound to it. Authenticate with one of:

- `code`: the six digit pairing code that the host shows.
- `token`: the token from an earlier `welcome`. Store it, and the user doesn't have to pair again. `welcome` only contains a `token` after a new pairing, so keep the old one if it is missing.
- `key`: the host key that the hub prints at launch. For hosts only.

A device without a code can send `"ask":true`. The request appears on the hub page, and the hub sends `{"t":"waiting"}` every second until someone answers, for up to five minutes. Keep sending `ping` during that time. The hub only answers with `pong` after `welcome`. The result is either `welcome` with a `token` or `denied`.

### welcome and denied

    {"t":"welcome","client":"<id>","hub":"<hub id>","version":"3.0.0","token":"...","now":81234567,
     "rev":41,"stage":{...}}

    {"t":"denied","code":"pairing|key|version|host_taken|bad_request","message":"..."}

The hub closes the connection after `denied`. It can also send `denied` with the code `pairing` later, when someone removes the device on the hub page. The device should then delete its token and ask for a code again.

## The stage document

`welcome.stage` contains the complete shared state. After that, the hub sends every change as a patch:

    {"t":"patch","rev":42,"ops":[[["subjects","cam1","channels","focal","value"],35.0],
                                 [["clients","abc"]]]}

Each op is `[path, value]` to set a value or `[path]` to delete one. A client that applies all ops in order has the same document as the hub. There are no other state events. The patches caused by a call always arrive before its reply.

![An iPad changes a value. The hub sends the same patch to every client and then answers the call](docs/images/stage-updates.svg)

    {
      "name": "shot010.blend",
      "clock": 41234567,
      "slate": {"scene": 24, "shot": "B", "take": 4},
      "host": {"app": "Blender 4.5.3", "file": "shot010.blend", "online": true, "can": ["pick", "bake"]} | null,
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
                         "created": 1766440000, "tc": 51723.4, "flag": "Link lost at 87",
                         "note": "Hold longer on the door", "sent": false,
                         "holes": [{"subject": "<id>", "frame": 86, "why": "link" | "motion" | "tracking", "who": "..."}],
                         "cameras": ["<id>"], "films": ["<id>"], "focal": 35, "fstop": 2.8}},
      "titles": {"24B": "The stranger at the gate"},
      "room": {"subject": "<id>" | null, "take": null, "angle": null, "other": null, "shift": 0,
               "t": 0, "at": 0, "speed": 1}
    }

### Subjects

A subject is a camera, a light or another object in the scene.

- `channels` are numbers that devices can change. Cameras use `focal` (mm), `focus` (metres along the view axis), `fstop` and `sensor` (width in mm). A host can publish any other float as a channel, and devices show it as a control. The `marks` of a channel are saved values.
- `marks` of a subject are saved positions.
- `focus.at` is the focus point in the picture, from 0 to 1 starting at the top left. The host updates it while it follows something.

### Rigs, views and motion

- `rigs` has an entry for each subject that a device has operated. The entry appears with the first `rig.grab`, so a subject without an entry is free. A rig connects a subject to the device that operates it, called the operator. `engaged` is false while the subject is on hold, and `asking` is a client that wants control. `scale`, `steady` (smoothing from 0 to 1) and `lock` are applied to the operator's motion.
- `views` lists the cameras for which the host has to render video.
- `motion` counts the devices that follow every movement of a subject. The host sends a pose each time such a subject moves. For other subjects, about ten poses a second are enough.

### Timeline and timecode

The hub does not send frame numbers while the timeline runs. While `state` is `playing` or `recording`, the current frame is `frame + (now - at) / 1e6 * fps` in hub time. While it is `stopped`, the current frame is `frame`.

`clock` is the local time of day at hub time 0. Timecode is `(clock + now) / 1e6` seconds after midnight. The `tc` of a take is the timecode of its first frame, in seconds.

### Takes

- `created` is when the recording stopped, in seconds since 1970 (UTC).
- `flag` describes the first problem during the take, with its frame on the timeline. It is empty if there was none.
- `holes` lists the places where motion is missing. Frames count from the start of the take.
- `sent` is true when the take has been turned into keyframes in the DCC.
- `films` lists the cameras that have a movie.

### Room

`room` controls the big screen, a second window of the hub page that shows only the picture. It shows either a live `subject`, or a `take` with one of its cameras as `angle`. `other` is a second take for comparison, which starts `shift` seconds later. The position in `take`, in seconds, is `t + (now - at) / 1e6 * speed`. The position in `other` is `shift` seconds less.

## Calls

    {"t":"call","id":7,"m":"rig.grab","p":{"subject":"cam1"}}
    {"t":"ret","id":7,"ok":true,"r":{}}
    {"t":"ret","id":7,"ok":false,"code":"busy","message":"Sam's iPad is operating Camera"}

A call without an `id` gets no reply. Use that for frequent updates, such as wheels and thumbsticks.

| code | Meaning |
|---|---|
| `bad_request` | A parameter is missing or invalid |
| `not_found` | The subject, channel, mark, take or device does not exist |
| `busy` | Another device operates the subject, or a recording is running |
| `denied` | Not possible in the current state, for example `rig.engage` without a subject |
| `taken` | Another take has this slate |
| `unsupported` | The host or the computer can't do this |
| `no_host` | No DCC is connected |
| `disk` | The hub could not read or write a file |
| `unknown` | The method does not exist |

Replies to `host.*` calls can contain other codes from the plugin.

While a device operates a subject, other devices get `busy` when they try to change its channels, its focus or the marks on its channels, or to move it to a saved position. All devices can add and remove saved positions.

### Motion

A device has to grab a subject before it can move it. The subject is on hold until the device calls `rig.engage`.

![A subject is free, on hold or moving. Another device gets control when the operator accepts](docs/images/operator.svg)

| method | params | notes |
|---|---|---|
| `rig.grab` | subject | Become the operator |
| `rig.release` | | Give up control. A client that asked for control gets it |
| `rig.ask` | subject | Ask the operator for control. Sets `asking`. If the subject has no operator, or the operator is offline, the client gets control at once. During a recording, asking for the subject of an offline operator fails with `busy` |
| `rig.answer` | give | The operator accepts or declines. Accepting fails with `busy` during a recording |
| `rig.engage` | on | `false` holds the subject still while the device moves |
| `rig.config` | scale, steady, lock | Any subset. The subject does not jump when these change |
| `rig.drive` | move [x,y,z], turn | Thumbstick input, in m/s along the subject's heading and in degrees per second |
| `rig.home` | | Return to where the subject was when it was grabbed |
| `mark.set` | subject, name | Save the position and the values of all channels. Returns its `id` |
| `mark.go` `mark.drop` | subject, id | Return to a saved position and its values, or remove it |
| `motion.open` `motion.close` | subject | Receive every movement of a subject as pose samples, without video. Returns its `handle`. Not available to hosts, because they receive these poses anyway |

### Channels and focus

| method | params | notes |
|---|---|---|
| `channel.set` | subject, channel, value | Setting `focus` ends auto focus |
| `channel.go` | subject, channel, value, time | The hub moves the value there in `time` seconds |
| `channel.mark` | subject, channel, value | Save a value, or the current one. Returns its id |
| `channel.unmark` | subject, channel, id | |
| `focus.set` | subject, mode | Modes other than `manual` need a host with `focus` in `can`. A host reports what it follows with `target`, `at` and `depth`. `depth` is in metres and sets the `focus` channel in the modes `auto` and `track` |

### Video

| method | params | notes |
|---|---|---|
| `view.open` `view.close` | subject, height, fps | Start or stop receiving video of a camera, and its position |
| `view.key` | subject | Request a video keyframe, a picture that can be decoded without the ones before it |

### Timeline and takes

| method | params | notes |
|---|---|---|
| `slate.set` | scene, shot, take | Names the next take |
| `timeline.play` `timeline.pause` | | |
| `timeline.seek` | frame | |
| `timeline.set` | fps, start, end, loop, autocut | `autocut` stops a recording at the end |
| `take.record` `take.cut` | | `take.record` fails with `denied` if nobody operates a subject. `take.cut` returns `{id, take}` |
| `take.play` | take | Play a take back. Its rigs are on hold during playback |
| `take.close` | | End playback and restore everything to where it was |
| `take.flag` | why | Note a problem on the take that is being recorded |
| `take.thumb` | take | Returns `{picture}`, a keyframe in base64, or null. It has the layout of kind 3 without `kind` and `seq`, so it starts with `handle` |
| `take.edit` | take, name, rating, note, scene, shot, number | Fails with `taken` if that slate exists. A host can also set `sent` |
| `take.drop` `take.restore` `take.get` | take | `take.drop` moves the files to a trash folder and `take.restore` brings them back. `take.get` returns the full take |

### Hosts

These calls are for hosts:

| method | params | notes |
|---|---|---|
| `stage.publish` | name, app, can, subjects, timeline, takes_dir | Returns `{handles}` with the handle of each subject. Removes subjects that are not in `subjects`. `takes_dir` has to be an absolute path |
| `subject.put` | id, subject | Add or change a subject. Returns its `{handle}` |
| `subject.drop` | id | |

The hub forwards `host.*` calls to the host and returns its reply. A host lists the ones it supports in `host.can`. The host receives a normal `call` with the client's id in `from`, and answers with `ret`:

    {"t":"call","id":12,"m":"host.pick","p":{"subject":"cam1","u":0.5,"v":0.5},"from":"<client id>"}

| method | params | notes |
|---|---|---|
| `host.pick` | subject, u, v | Returns `{hit, depth, name}` for a point in the picture |
| `host.track` | subject, u, v | Keep focus on the object at that point. Returns `{hit, name}`. If `hit` is true, the hub sets the focus mode to `track` and `target` to `name` |
| `host.bake` | take | Turn a take into keyframes |
| `host.camera` | from | Add a camera. The parameter `from` is the id of the camera that the client is viewing, and can be missing. Returns `{subject}` with the id of the new camera |
| `host.restart` | | Stop the hub and start it again with the same `--port` |

`focus` in `can` has no method. It means that the host follows people in the mode `auto`, and turns depth of field off in the mode `off`.

### Hub management

These calls are for hosts and the desk:

| method | params | notes |
|---|---|---|
| `hub.pairing` | | Returns `{code, address, port, url, qr, open, paired}`. `url` is the pairing link, and `qr` is a list of rows of 0 and 1. The code changes after five wrong attempts, so request it each time you show it |
| `hub.forget` | device | Remove a paired device and disconnect it. Without `device`, remove all pairings and create a new code. Connected devices then stay connected until they leave |
| `hub.set` | name, open, picture | `open` lets anyone connect without a code. `picture` limits the video for devices: 0 full, 1 540p, 2 360p |
| `hub.small` | device, on | Send the smallest video to one device |
| `hub.signals` | | Returns `{devices, host}` for the last half hour, with one value per second, oldest first. `devices` has the lists `rtt` (ms), `loss` (%) and `fps` for each device. `host` lists the time from a pose to its picture in ms. -1 means that there is no value |
| `hub.reveal` | | Open the takes folder |
| `hub.restart` `hub.stop` | | `hub.restart` needs a host with `restart` in `can` |
| `join.answer` | device, yes, subject | Answer a device that asks to connect. `subject` assigns it a camera |
| `rig.give` | subject, device | Assign a camera to a device, or take it away without `device` |
| `room.show` | any field of `room` | |
| `shot.title` | shot, title | |
| `take.export` | takes, what | `movie`, `path` (USD) or `list` (CSV). Returns `{folder, files}` when the files are written |

## Poses

A pose sample (kind 2) has 44 bytes:

    u16 handle | u16 flags | u32 seq | u64 t | f32 x y z | f32 qx qy qz qw

![Byte layout of a frame, a pose sample, a picture and raw pixels](docs/images/binary-messages.svg)

| Direction | `handle` | `t` |
|---|---|---|
| Device to hub | 0 | The device's clock |
| Hub to host | The subject | Copied from the device's sample, or 0 if the movement comes from a thumbstick, a saved position or a take |
| Host to hub, when a subject moves in the DCC | The subject | 0 |
| Hub to device, for a camera it is viewing | The subject | 0. Sent up to 20 times a second while the camera moves, and about once a second while it is still |
| Hub to device, for a subject opened with `motion.open` | The subject | Hub time of the movement. Sent for every movement |

`seq` increases with every sample. A device has to increase it by exactly one, because the hub counts gaps as lost samples. Ignore a sample if its `seq` is not newer than the last one with the same `handle`.

### Following a subject

After `motion.open`, a device receives every movement of the subject, whoever caused it. While the subject is still, the hub repeats its position about once a second in case the last sample was lost. Call `motion.open` again after a reconnect, and when a subject leaves the stage and returns, because it then has a new `handle`.

Hardware should not use the newest sample directly. Run slightly behind hub time and interpolate between the two samples around that moment. This hides packets that arrive late by less than the delay. Ignore a sample whose `t` is not later than the previous one. This can happen when a thumbstick and a phone move the subject at the same time.

When a take is playing and `take.get` has poses for the subject, use those with the timeline's clock instead of the samples. A subject that only follows its own animation has no poses in the take, so keep using the samples for it. `examples/hardware/bridge.py` implements this with a delay of 80 ms.

## Pictures

An encoded picture (kind 3) has its own stream. The hub closes the stream after the picture.

    u8 kind | u32 seq | u16 handle | u8 codec (0 = H.264) | u8 flags (bit 0 keyframe) |
    u16 w | u16 h | u64 t | NAL units

NAL units have four byte length prefixes. Keyframes start with SPS and PPS. `t` is the `t` of the pose that the picture was rendered with, so the operator's device can measure the delay between a movement and its picture with its own clock.

Streams can finish out of order. `seq` increases by one for each picture of a handle. Decode pictures in that order, and skip ahead when a keyframe arrives. If the hub resets a stream, discard that picture. A keyframe follows.

When a connection is too slow, the hub lowers the bitrate. The bitrate rises again when the connection recovers. Devices that watch the same camera share an encoder, so one slow connection lowers the bitrate for all of them. If all of them are slow, the hub also skips pictures before encoding them. If only one device falls behind, the hub stops sending pictures to it, encodes a keyframe and continues from there.

The hub does not send keyframes at regular intervals. A device that needs one calls `view.key`.

## Raw pixels

The host sends raw pixels (kind 4) for every entry in `views`, and the hub encodes them:

    u16 handle | u8 format (0 RGBA, 1 BGRA) | u8 flags (bit 0 bottom row first) | u16 w | u16 h | u64 t | w*h*4 bytes

`t` is the `t` of the newest pose that the picture shows. Use each value once, and send 0 if the camera has not moved since the last picture.

Each channel has 8 bits. HDR formats are not supported. Send the colors as the DCC shows them on screen, with its color management applied.

Width and height have to be even and at least 64. The hub drops other pictures. A picture can have at most as many pixels as 3840 x 2160, in any shape. A larger picture closes the connection.

During a recording, `views` includes the cameras that are being recorded, even if nobody is watching them.

## The hub page

The hub serves a web page on loopback, on the same port number as the device port if it is free. It prints the address at launch as `page`. The part after `#` is an access key that stays the same between launches. The hub refuses requests from other origins and other host names.

The page opens a WebSocket at `/link` and sends `hello` with the `role` `desk` and the `key`. Text messages are JSON. Binary messages are a kind byte and a body. The hub uses them for pictures (kind 3) and for the poses of the cameras that the page is viewing (kind 2). The desk has its own encoder, so it does not affect the video that devices receive.

After `welcome` the desk also receives:

    {"t":"desk","devices":{"<id>":{"name","app","online","paired","watch","signal":[ms, % lost, pictures],
     "weak","small"}},"asks":{"<id>":"<name>"},"host_ms":..,"pairing":{...},"own_name":..,"open":false,
     "picture":0,"folder":"...","free":<bytes>}
    {"t":"bye","again":true}

`weak` is the hub time at which a device started having connection problems, or null. The hub sends `bye` after `hub.stop` or `hub.restart`. `again` is true if a new hub is about to start. When the DCC stops the hub, the connection closes without `bye`.

`GET /pic/<take>` returns the thumbnail of a take with the layout of kind 3, without `kind` and `seq`. `GET /film/<take>/<n>` returns the movie of camera `n` in `films`, counted from 0. It requires a `Range` header in the form `bytes=<first>-<last>` or `bytes=<first>-`, and returns at most 8 MiB per request. Both need the header `Authorization: Bearer <key>`.

## Take files

A take is saved as `<takes_dir>/take_<number>_<id>.mstake`. It is plain JSON with one value per timeline frame:

    {"msp":3,"id":"...","name":"24B_T03","scene":24,"shot":"B","tc":51723.4,"fps":24,"start":1,"frames":120,
     "subjects":{"cam1":{"name":"Camera","kind":"camera",
        "pose":[[x,y,z,qx,qy,qz,qw],...],"channels":{"focal":[35,...]}}}}

If `pose` is empty, no device moved that subject. Apply only its channels and leave its own animation unchanged.

| File | Contents |
|---|---|
| `take_<number>_<id>_1.mp4`, `_2.mp4` ... | A movie of each camera in H.264, with a keyframe every 12 frames. Frame 40 of the take is frame 40 of the movie. If the encoder falls behind, the previous picture is repeated |
| `take_<number>_<id>.pic` | The take's thumbnail, with the layout of kind 3 without `kind` and `seq` |
| `shots.json` | Titles of the shots |
| `trash/` | Removed takes |
| `exports/` | Exported files |

Movies keep their names when the number of a take changes. `films` in the take file maps each camera to the name of its movie.
