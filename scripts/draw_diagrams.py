#!/usr/bin/env python3
"""Draw the diagrams of the documentation: scripts/draw_diagrams.py writes docs/images/*.svg."""
import pathlib
from html import escape as esc

# name: (light, dark)
C = dict(bg=("#f4f5fa", "#161823"), ink=("#1b1d2a", "#eceef6"), soft=("#565b6e", "#a7adc0"),
         box=("#ffffff", "#212432"), line=("#c0c5d6", "#444a60"), hub=("#2f3aa0", "#3d49bd"),
         motion=("#3546c8", "#7f8eff"), video=("#b9560a", "#ffb04a"), control=("#6a7086", "#a0a3ae"),
         red=("#c8281f", "#ff7468"), zone=("#e9ebf4", "#1d2030"))
FONT = '-apple-system,BlinkMacSystemFont,"Segoe UI",Helvetica,Arial,sans-serif'
MONO = 'ui-monospace,SFMono-Regular,Menlo,Consolas,monospace'

def css(pick, scope=""):
    c = {k: pick(v) for k, v in C.items()}
    rules = {
        "text": f"font:13px {FONT};fill:{c['ink']}", ".t": "font-weight:600;font-size:15px", ".s": f"fill:{c['soft']}",
        ".k": f"font:12px {MONO}", ".on": "fill:#fff", ".ons": "fill:#d5d9ff", ".bg": f"fill:{c['bg']}",
        ".box": f"fill:{c['box']};stroke:{c['line']}", ".hub": f"fill:{c['hub']}", ".zone": f"fill:{c['zone']}",
        ".ghost": f"fill:{c['box']};stroke:{c['control']};stroke-width:1.5;stroke-dasharray:3 3", ".edge": f"fill:none;stroke:{c['line']}", ".dash": "stroke-dasharray:5 5", ".thin": f"fill:none;stroke:{c['ink']};stroke-width:1.5",
        ".halo": f"paint-order:stroke;stroke:{c['bg']};stroke-width:6px;stroke-linejoin:round",
        ".haloz": f"paint-order:stroke;stroke:{c['zone']};stroke-width:6px;stroke-linejoin:round",
    }
    for k in ("motion", "video", "control", "red", "ink"):
        rules[f".{k}"] = f"fill:none;stroke:{c[k]};stroke-width:2"
        rules[f".f{k}"] = f"fill:{c[k]}"
    return "".join(f"{scope}{s}{{{r}}}" for s, r in rules.items())

class D:
    def __init__(s, name, w, h, label):
        s.name, s.w, s.h, s.label, s.o = name, w, h, label, []
    def raw(s, x): s.o.append(x); return s
    def rect(s, x, y, w, h, c="box", r=3): return s.raw(f'<rect class="{c}" x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}"/>')
    def text(s, x, y, t, c="", a="start"):
        an = "" if a == "start" else f' text-anchor="{a}"'
        cl = f' class="{c}"' if c else ""
        return s.raw(f'<text{cl} x="{x}" y="{y}"{an}>{esc(t, quote=False)}</text>')
    def box(s, x, y, w, h, title, lines=(), hub=False, a="middle", top=None):
        s.rect(x, y, w, h, "hub" if hub else "box")
        n = len(lines); th = 18 * n + (16 if title else 0)
        ty = y + (h - th) / 2 + 13 if top is None else y + top
        tx = x + w / 2 if a == "middle" else x + 14
        if title: s.text(tx, round(ty, 1), title, "t on" if hub else "t", a); ty += 20
        for l in lines: s.text(tx, round(ty, 1), l, "ons" if hub else "s", a); ty += 18
        return s
    def line(s, d, c="control", end=True, start=False, dash=False):
        m = f' marker-end="url(#{s.name}-{c})"' if end else ""
        m += f' marker-start="url(#{s.name}-{c})"' if start else ""
        return s.raw(f'<path class="{c}{" dash" if dash else ""}" d="{d}"{m}/>')
    def dot(s, x, y, c="ink", r=3.5): return s.raw(f'<circle class="f{c}" cx="{x}" cy="{y}" r="{r}"/>')
    def step(s, x, y, n): return s.raw(f'<circle class="fink" cx="{x}" cy="{y}" r="10"/>').raw(f'<text class="bgt" x="{x}" y="{y+4.5}" text-anchor="middle">{n}</text>')
    def phone(s, x, y, w=46, h=26):
        s.raw(f'<rect class="thin" x="{x}" y="{y}" width="{w}" height="{h}" rx="4"/>')
        cx, cy = x + w / 2, y + h / 2
        return s.raw(f'<path class="thin" d="M{x+7} {cy+4}L{cx-3} {cy-4}L{cx+4} {cy+3}L{cx+9} {cy-1}L{x+w-7} {cy+4}"/>')
    def svg(s, style=True):
        used = [k for k in ("motion", "video", "control", "red", "ink") if any(f"#{s.name}-{k})" in o for o in s.o)]
        defs = "".join(f'<marker id="{s.name}-{k}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="9" markerHeight="9" markerUnits="userSpaceOnUse" orient="auto-start-reverse"><path class="f{k}" d="M0 0L10 5L0 10z"/></marker>' for k in used)
        extra = lambda i: f".bgt{{font-weight:600;font-size:12px;fill:{C['bg'][i]}}}"
        st = f"<style>{css(lambda v: v[0])}{extra(0)}@media(prefers-color-scheme:dark){{{css(lambda v: v[1])}{extra(1)}}}</style>" if style else ""
        head = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s.w} {s.h}"' + (f' width="{s.w}" height="{s.h}"' if style else "") + f' role="img" aria-label="{esc(s.label)}">'
        return head + "\n" + st + (f"<defs>{defs}</defs>" if defs else "") + f'\n<rect class="bg" width="{s.w}" height="{s.h}" rx="6"/>\n' + "\n".join(s.o) + "\n</svg>\n"

ALL = []
def new(*a): d = D(*a); ALL.append(d); return d

# 1 ---------------------------------------------------------------- overview
d = new("overview", 840, 380, "Phones, tablets and hardware connect to the hub over the network. The hub, the DCC with its plugin and the hub page run on one computer.")
d.rect(352, 20, 468, 340, "zone", 4).text(368, 44, "Your computer", "s")
d.box(20, 66, 176, 104, "iPhone, iPad", ["Virtual camera"], top=66).phone(85, 82)
d.box(20, 226, 176, 104, "Hardware", ["Motion base, knobs"], top=66)
d.raw('<circle class="thin" cx="92" cy="254" r="12"/><path class="thin" d="M92 254L99 246M112 264h22l-5-12h-12z"/>')
d.box(372, 66, 140, 264, "Hub", ["Connections", "Smoothing", "Recording", "Video encoding"], hub=True)
d.box(664, 66, 140, 104, "DCC + plugin", ["Blender, or your", "own plugin"])
d.box(664, 226, 140, 104, "Hub page", ["Monitor and takes,", "in a browser"])
d.line("M196 98H368", "motion").text(274, 90, "motion, settings", "s", "middle")
d.line("M372 138H200", "video").text(274, 157, "live video", "s", "middle")
d.line("M196 258H368", "control").text(274, 250, "knob values", "s", "middle")
d.line("M372 298H200", "motion").text(274, 317, "object motion", "s", "middle")
d.text(274, 208, "QUIC, one UDP port", "", "middle")
d.line("M512 98H660", "motion").text(588, 90, "moves, settings", "s", "middle")
d.line("M664 138H516", "video").text(588, 157, "rendered frames", "s", "middle")
d.text(588, 184, "TCP", "", "middle").text(588, 230, "WebSocket", "", "middle")
d.line("M512 258H660", "video").text(588, 250, "live video, takes", "s", "middle")
d.line("M664 298H516", "control").text(588, 317, "commands", "s", "middle")

# 2 ---------------------------------------------------------------- round trip
d = new("round-trip", 840, 330, "A phone sends its position to the hub, the hub filters it, the plugin moves the camera and renders, the hub encodes the picture and the phone shows it.")
for y, n in ((20, "Phone"), (122, "Hub"), (224, "DCC + plugin")):
    d.rect(20, y, 800, 86, "zone").text(36, y + 48, n, "t")
d.box(128, 34, 144, 58, None, ["Reads motion data", "from its SDKs"])
d.box(276, 136, 140, 58, None, ["Applies scale,", "smoothing, locks"], hub=True)
d.box(420, 238, 142, 58, None, ["Moves the camera,", "renders the view"])
d.box(560, 136, 124, 58, None, ["Encodes H.264"], hub=True)
d.box(692, 34, 116, 58, None, ["Shows the", "picture"])
d.line("M272 63H346V132", "motion").text(356, 118, "position, rotation, time", "halo")
d.line("M416 165H491V234", "motion").text(481, 220, "camera pose", "halo", "end")
d.line("M562 267H622V198", "video").text(632, 220, "raw pixels", "halo")
d.line("M684 165H750V96", "video").text(740, 118, "video", "halo", "end")

# 3 ---------------------------------------------------------------- state
d = new("stage-updates", 840, 320, "An iPad calls channel.set. The hub changes the stage and sends the same patch to every client, then answers the call.")
d.box(20, 90, 120, 140, "iPad", ["turns a wheel"])
d.box(352, 40, 176, 240, "Hub", hub=True, top=30)
d.rect(368, 88, 144, 176, "box").text(440, 112, "The stage", "t", "middle").text(440, 132, "revision 42", "s", "middle")
d.text(384, 166, "lamp", "k").text(400, 186, "power 75", "k").text(384, 214, "cam1", "k").text(400, 234, "focal 35", "k")
d.box(668, 34, 152, 58, "iPhone").box(668, 131, 152, 58, "DCC + plugin").box(668, 228, 152, 58, "Hub page")
d.line("M140 120H348", "control").step(156, 104, 1).text(172, 109, "channel.set power 75", "k")
d.line("M352 164H144", "control").step(156, 148, 2).text(172, 153, "patch 42", "k")
d.line("M352 208H144", "control").step(156, 192, 3).text(172, 197, "ok", "k")
d.line("M528 63H664", "control").text(598, 55, "patch 42", "k", "middle")
d.line("M528 160H664", "control").text(598, 152, "patch 42", "k", "middle")
d.line("M528 257H664", "control").text(598, 249, "patch 42", "k", "middle")

# 4 ---------------------------------------------------------------- connection
d = new("connection", 840, 350, "One QUIC connection holds a control stream, pose datagrams and one stream per picture. A lost packet only delays the picture it belongs to.")
d.box(20, 20, 84, 310, "Device").box(736, 20, 84, 310, "Hub", hub=True)
d.rect(112, 20, 616, 310, "zone").text(128, 44, "One QUIC connection, one UDP port", "s")
d.text(128, 80, "Control stream", "t").text(128, 98, "reliable, in order", "s")
d.line("M290 86H716", "control", start=True)
for x, t in ((330, "hello"), (420, "welcome"), (520, "call"), (610, "patch")): d.rect(x, 74, 70, 24).text(x + 35, 90, t, "k", "middle")
d.text(128, 150, "Datagrams", "t").text(128, 168, "poses, not resent", "s")
d.line("M290 156H716", "motion", start=True)
for i, x in enumerate(range(322, 690, 46)):
    if i == 3: d.rect(x, 144, 28, 24, "zone").raw(f'<rect class="ghost" x="{x}" y="144" width="28" height="24"/>').text(x + 14, 188, "lost", "s", "middle")
    else: d.rect(x, 144, 28, 24)
d.text(128, 232, "Picture streams", "t").text(128, 250, "one for each picture", "s")
for y, n, late in ((214, 101, 0), (248, 102, 1), (282, 103, 0)):
    d.line(f"M716 {y+11}H294", "video")
    if late:
        for x in (384, 412, 440, 496, 524): d.rect(x, y, 24, 22)
        d.rect(466, y, 28, 22, "zone").raw(f'<rect class="ghost" x="468" y="{y}" width="24" height="22"/>').text(560, y + 16, "one packet resent", "haloz")
    else:
        for x in range(384, 530, 28): d.rect(x, y, 24, 22)
        d.text(560, y + 16, "complete", "haloz")
    d.text(340, y + 16, str(n), "k haloz", "middle")

# 5 ---------------------------------------------------------------- pairing
d = new("pairing", 840, 326, "Three ways to connect: with a code, by asking on the hub page, and with a token from an earlier connection.")
for i, title in enumerate(("With the pairing code", "Without a code", "With a saved token")):
    x = 20 + i * 270; l, r = x + 50, x + 210
    d.rect(x, 20, 260, 286, "zone").text(x + 16, 46, title, "t").raw(f'<path class="edge" d="M{l} 92V294M{r} 92V294"/>')
    d.box(l - 34, 64, 68, 28, None, ["Device"]).box(r - 34, 64, 68, 28, None, ["Hub"], hub=True)
    def go(y, t, back=False): d.line(f"M{r} {y}H{l+3}" if back else f"M{l} {y}H{r-3}", "control").text(x + 130, y - 8, t, "k", "middle")
    def say(y, a, c="s"): d.text(x + 130, y, a, c, "middle")
    if i == 1:
        go(128, "hello + ask"); go(166, "waiting", True); say(183, "every second"); say(216, "someone answers", ""); say(233, "on the hub page", ""); go(270, "welcome + token", True); say(287, "or denied")
    else:
        go(128, ("hello + code", "", "hello + token")[i]); go(170, ("welcome + token", "", "welcome")[i], True); say(208, "calls, patches, poses"); say(226, "and pictures follow")

# 6 ---------------------------------------------------------------- layouts
d = new("binary-messages", 840, 368, "Byte layout of the control frame, the pose sample, the picture and the raw pixels.")
def row(y, title, note, cells):
    d.text(20, y, title, "t").text(820, y, note, "s", "end")
    x = 20; tot = sum(c[2] for c in cells); 
    for n, size, w, *k in cells:
        ww = 800 * w / tot
        d.rect(round(x, 1), y + 10, round(ww, 1), 42, "box", 0).text(round(x + ww / 2, 1), y + 28, n, "k", "middle").text(round(x + ww / 2, 1), y + 45, size, "s", "middle"); x += ww
row(32, "Control stream and host TCP", "5 bytes, then the body", [("length", "u32", 2), ("kind", "u8", 1.2), ("body", "length - 1 bytes", 9)])
row(120, "Pose sample, kind 2", "44 bytes after the kind", [("handle", "u16", 1.1), ("flags", "u16", 1.1), ("seq", "u32", 1.4), ("t", "u64", 2), ("x  y  z", "3 x f32", 2.6), ("qx  qy  qz  qw", "4 x f32", 3.4)])
row(208, "Picture, kind 3", "21 bytes with the kind, then H.264", [("kind", "u8", 1), ("seq", "u32", 1.4), ("handle", "u16", 1.1), ("codec", "u8", 1), ("flags", "u8", 1), ("w", "u16", 1), ("h", "u16", 1), ("t", "u64", 1.8), ("NAL units", "H.264", 3)])
row(296, "Raw pixels, kind 4", "16 bytes after the kind, then the pixels", [("handle", "u16", 1.1), ("format", "u8", 1.1), ("flags", "u8", 1), ("w", "u16", 1), ("h", "u16", 1), ("t", "u64", 1.8), ("pixels", "w x h x 4 bytes", 4.6)])

# 7 ---------------------------------------------------------------- space
d = new("coordinates", 840, 336, "The stage is Y up and right handed in metres. Blender is Z up and right handed. Unreal is Z up, left handed and in centimetres.")
def axes(x, title, note, look, r, u, f, b, conv):
    d.rect(x, 20, 260, 296, "zone").text(x + 16, 46, title, "t").text(x + 16, 66, note, "s").text(x + 16, 84, look, "s")
    ox, oy = x + 118, 200
    d.line(f"M{ox} {oy}H{ox+76}", "ink").text(ox + 84, oy + 5, r, "t")
    d.line(f"M{ox} {oy}V{oy-80}", "ink").text(ox + 8, oy - 72, u, "t")
    if f: d.line(f"M{ox} {oy}L{ox+50} {oy-42}", "ink").text(ox + 56, oy - 40, f, "t")
    if b: d.line(f"M{ox} {oy}L{ox-50} {oy+42}", "ink").text(ox - 66, oy + 48, b, "t")
    d.text(x + 16, 280, "A stage position is" if conv == "x, y, z" else "A stage position becomes", "s").text(x + 16, 299, conv, "k")
axes(20, "MotionStage", "Y up, right handed, metres", "Cameras look along -Z", "X", "Y", None, "Z", "x, y, z")
axes(290, "Blender", "Z up, right handed, metres", "Cameras look along their -Z", "X", "Z", "Y", None, "x, -z, y")
axes(560, "Unreal Engine", "Z up, left handed, centimetres", "Cameras look along their +X", "Y", "Z", "X", None, "-100 z, 100 x, 100 y")

# 8 ---------------------------------------------------------------- host API
d = new("host-api", 840, 566, "The calls between a plugin and the hub, grouped into scene, motion, video, requests and takes.")
d.box(20, 20, 130, 526, "Your plugin", ["on the DCC's", "main thread"]).box(690, 20, 130, 526, "Hub", ["a separate", "process"], hub=True)
y = 44
for title, rows in (("Scene", ((1, "cameras, objects and their values", "publish, put, drop", "control"),)),
                    ("Motion and settings", ((0, "where each subject is now", "take_poses", "motion"), (0, "values that changed", "on_patch", "control"), (1, "changes made in the DCC", "send_pose, put", "motion"))),
                    ("Video", ((0, "cameras that need video", 'stage["views"]', "control"), (1, "a rendered picture", "send_pixels", "video"))),
                    ("Requests from devices", ((0, "for example tap to focus", "on_call", "control"), (1, "the answer", "return", "control"))),
                    ("Takes", ((1, "a finished take", "take.get", "control"), (0, "poses and settings for every frame", "", "motion")))):
    d.text(172, y, title, "t"); y += 26
    for way, what, name, c in rows:
        d.text(172, y, what, "s").text(668, y, name, "k", "end").line(f"M154 {y+8}H686" if way else f"M690 {y+8}H154", c); y += 30
    y += 12

# 9 ---------------------------------------------------------------- hardware chain
d = new("hardware", 840, 200, "Object motion goes from the DCC through the hub and a Raspberry Pi to an Arduino that moves servos. Knob values go the other way.")
d.box(20, 30, 116, 110, "DCC", ["An object", "in the scene"]).box(222, 30, 96, 110, "Hub", hub=True)
d.box(424, 30, 124, 110, "bridge.py", ["Raspberry Pi", "or a computer"]).box(642, 30, 178, 110, "Arduino", ["Servos for pitch, roll", "and heave, two knobs,", "a stop switch"])
for a, b, up, dn in ((136, 222, "motion", "knob value"), (318, 424, "motion", "knob value"), (548, 642, "positions", "knob value")):
    d.line(f"M{a} 68H{b-4}", "motion").line(f"M{b} 106H{a+4}", "control")
    d.text((a + b) / 2, 60, up, "s", "middle").text((a + b) / 2, 124, dn, "s", "middle")
d.text(179, 172, "TCP", "", "middle").text(371, 172, "QUIC, network", "", "middle").text(595, 172, "USB serial", "", "middle")

# 10 --------------------------------------------------------------- wiring
d = new("wiring", 840, 440, "Wiring of the example board: servos on pins 9, 10 and 11 with their own 5 volt supply, knobs on A0 and A1, a normally closed stop switch on pin 2.")
d.rect(340, 40, 160, 370).text(420, 66, "Arduino Uno", "t", "middle").text(420, 84, "5 V board", "s", "middle")
def pin(x, y, n, side): d.dot(x, y, "ink", 4); d.text(x + (12 if side == "l" else -12), y + 4.5, n, "k", "start" if side == "l" else "end")
def part(x, y, w, h, n, sub): d.rect(x, y, w, h).text(x + 14, y + h / 2 - 3, n, "t").text(x + 14, y + h / 2 + 16, sub, "s")
def wire(p, c): d.line(p, c, end=False)
# left
wire("M340 100H236V216", "red"); wire("M190 134H236M190 216H236", "red")
wire("M190 152H340", "motion"); wire("M190 234H340", "motion")
wire("M190 170H270V368H190M190 252H270M270 296H340", "ink")
wire("M190 350H340", "motion")
for p in ((236, 134), (270, 252), (270, 296)): d.dot(*p, "red" if p[0] == 236 else "ink")
part(40, 120, 150, 64, "Knob 0", "10k")
part(40, 202, 150, 64, "Knob 1", "10k"); part(40, 326, 150, 64, "Stop switch", "normally closed")
for y, n in ((100, "5V"), (152, "A0"), (234, "A1"), (296, "GND"), (350, "2")): pin(340, y, n, "l")
# right
for y in (104, 184, 264):
    wire(f"M500 {y}H650", "motion"); wire(f"M600 {y+18}H650", "red"); wire(f"M572 {y+36}H650", "ink")
wire("M600 122V356H650", "red"); wire("M572 140V386H650", "ink"); wire("M500 386H572", "ink")
for p in ((600, 202), (600, 282)): d.dot(*p, "red")
for p in ((572, 220), (572, 300), (572, 386)): d.dot(*p, "ink")
for y, n in ((90, "Pitch"), (170, "Roll"), (250, "Heave")): part(650, y, 150, 64, n, "servo")
part(650, 338, 150, 64, "5 V supply", "for the servos only"); d.text(643, 351, "+", "", "end").text(643, 381, "-", "", "end")
for y, n in ((104, "9"), (184, "10"), (264, "11"), (386, "GND")): pin(500, y, n, "r")
for x, c, t in ((40, "motion", "signal"), (120, "red", "5 V"), (184, "ink", "ground")): d.line(f"M{x} 60h20", c, end=False).text(x + 27, 64, t, "s")

# 11 --------------------------------------------------------------- hold
d = new("hold", 840, 300, "Walk forward and the camera moves. Hold, and it stays while you walk back. Release, walk forward again, and it continues from where it was.")
for i, (title, me, cam) in enumerate((("1. Move", (0, 1), (0, 1)), ("2. Hold and walk back", (1, 0), (1, 1)), ("3. Release and continue", (0, 1), (1, 2)))):
    x = 20 + i * 270; at = lambda k: x + 50 + k * 80
    d.text(x, 38, title, "t")
    d.rect(x, 54, 260, 104, "zone").text(x + 12, 74, "Your room", "s").rect(x, 168, 260, 112, "zone").text(x + 12, 188, "The scene", "s")
    def device(p, c): d.raw(f'<rect class="{c}" x="{p-19}" y="98" width="38" height="22" rx="4"/>')
    def camera(p, c): d.raw(f'<path class="{c}" d="M{p-14} 210h19v18h-19zM{p+5} 216l9-6v18l-9-6z"/>')
    def go(a, b, y, c): s = 1 if b > a else -1; d.line(f"M{a+23*s} {y}H{b-23*s}", c, dash=c == "control")
    a, b = map(at, me); device(a, "ghost"); device(b, "fink"); go(a, b, 109, "control" if i == 1 else "motion")
    d.text(a, 142, "start", "s", "middle").text(b, 142, "now", "s", "middle")
    d.raw(f'<path class="edge" d="M{x+30} 252h200M{at(0)} 247v10M{at(1)} 247v10M{at(2)} 247v10"/>')
    a, b = map(at, cam)
    if a != b: camera(a, "ghost"); go(a, b, 219, "motion")
    else: d.text(b + 22, 224, "stays", "s")
    camera(b, "fink")

# 12 --------------------------------------------------------------- take
d = new("take", 840, 320, "The hub saves each take as a motion file and one movie per camera. They can be played back, turned into keyframes in the DCC, or exported.")
d.box(20, 95, 130, 130, "Record", ["Every camera", "and object that", "a device moves"], hub=True)
d.rect(212, 30, 268, 260, "zone").text(228, 54, "The takes folder", "s")
d.box(228, 72, 236, 88, "Motion file", ["Poses and settings,", "one sample per frame"]).box(228, 184, 236, 88, "Movies", ["One for each camera"])
d.line("M150 160H208", "control")
for y, t, s in ((30, "Play back", ("On a device or", "the hub page")), (121, "Keyframes", ("One key per frame,", "in the DCC")), (212, "Export", ("Movies, USD camera", "paths, a CSV shot list"))):
    d.box(600, y, 220, 78, t, s)
d.line("M480 160H540V69H596", "control").line("M540 160H596", "control").line("M540 160V251H596", "control")

# 13 --------------------------------------------------------------- operator
d = new("operator", 840, 356, "A subject is free, on hold or moving. rig.grab takes it on hold, rig.engage starts and stops the movement, and rig.release frees it. Another device gets it with rig.ask when the operator accepts.")
d.box(20, 64, 150, 96, "Free", ["no operator"])
d.rect(400, 20, 420, 164, "zone").text(416, 44, "One device is the operator", "s")
d.box(416, 64, 150, 96, "On hold", ["The subject stays"]).box(654, 64, 150, 96, "Moving", ["It follows the device"])
d.line("M170 96H412").text(285, 88, "rig.grab", "k", "middle")
d.line("M400 130H174").text(285, 150, "rig.release", "k", "middle").text(285, 168, "or offline for 10 seconds", "s", "middle")
d.line("M566 96H650").text(610, 88, "engage on", "k", "middle").line("M654 130H570").text(610, 150, "engage off", "k", "middle")
d.text(20, 222, "When another device wants control", "t")
for x, t, ls in ((20, "rig.ask", ["The other device asks"]), (305, "rig.answer", ["The operator accepts"]), (590, "New operator", ["The other device has", "the subject, on hold"])): d.box(x, 240, 230, 92, t, ls)
d.line("M250 286H301").line("M535 286H586")

out = pathlib.Path(__file__).resolve().parent.parent / "docs/images"
for d in ALL:
    (out / f"{d.name}.svg").write_text(d.svg(), "utf-8")
print(len(ALL), "diagrams")
