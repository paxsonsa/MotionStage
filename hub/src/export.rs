//! Takes as files for other programs: a USD camera, or a list for a spreadsheet.
use std::fmt::Write;

use crate::take::{TakeFile, TakeTrack};

/// USD names are letters, digits and underscores.
fn prim(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    s
}

/// The stage already uses USD's own space: metres, Y up, cameras looking down -Z.
pub fn usda(take: &TakeFile) -> String {
    let i = &take.info;
    let last = i.start + i.frames.saturating_sub(1) as f64;
    let mut o = format!(
        "#usda 1.0\n(\n    defaultPrim = \"{0}\"\n    metersPerUnit = 1\n    upAxis = \"Y\"\n    startTimeCode = {1}\n    endTimeCode = {last}\n    \
         timeCodesPerSecond = {2}\n    framesPerSecond = {2}\n)\n\ndef Xform \"{0}\"\n{{\n", prim(&i.name), i.start, i.fps);
    let mut used = vec![];
    for t in take.subjects.values().filter(|t| !t.pose.is_empty()) {
        let mut name = prim(&t.name);
        while used.contains(&name) {
            name.push('_');
        }
        track(&mut o, &name, t, i.start);
        used.push(name);
    }
    o.push_str("}\n");
    o
}

fn track(o: &mut String, name: &str, t: &TakeTrack, start: f64) {
    let camera = t.kind == "camera";
    let _ = write!(o, "    def {} \"{name}\"\n    {{\n", if camera { "Camera" } else { "Xform" });
    samples(o, "double3 xformOp:translate", start, t.pose.iter().map(|p| format!("({}, {}, {})", p[0], p[1], p[2])));
    samples(o, "quatf xformOp:orient", start, t.pose.iter().map(|p| format!("({}, {}, {}, {})", p[6], p[3], p[4], p[5])));
    if camera {
        // USD measures lenses and sensors in tenths of a scene unit. That is 100 mm here.
        for (channel, attr, scale) in [("focal", "float focalLength", 0.01), ("sensor", "float horizontalAperture", 0.01),
                                       ("focus", "float focusDistance", 1.0), ("fstop", "float fStop", 1.0)] {
            if let Some(v) = t.channels.get(channel).filter(|v| !v.is_empty()) {
                let tidy = |x: f64| ((x * scale * 1e6).round() / 1e6).to_string();
                if v.iter().all(|x| x == &v[0]) {
                    let _ = writeln!(o, "        {attr} = {}", tidy(v[0]));
                } else {
                    samples(o, attr, start, v.iter().map(|x| tidy(*x)));
                }
            }
        }
    }
    o.push_str("        uniform token[] xformOpOrder = [\"xformOp:translate\", \"xformOp:orient\"]\n    }\n");
}

fn samples(o: &mut String, attr: &str, start: f64, values: impl Iterator<Item = String>) {
    let _ = writeln!(o, "        {attr}.timeSamples = {{");
    for (f, v) in values.enumerate() {
        let _ = writeln!(o, "            {}: {v},", start + f as f64);
    }
    o.push_str("        }\n");
}

/// `HH:MM:SS:FF`
pub fn timecode(seconds: f64, fps: f64) -> String {
    let s = seconds.max(0.0);
    let whole = s as u64;
    format!("{:02}:{:02}:{:02}:{:02}", whole / 3600 % 24, whole / 60 % 60, whole % 60, (s.fract() * fps) as u64)
}

pub fn csv(takes: &[&TakeFile]) -> String {
    let quoted = |s: &str| {
        // A cell that starts like a formula would run in a spreadsheet.
        let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.into() };
        format!("\"{}\"", s.replace('"', "\"\"").replace(['\n', '\r'], " "))
    };
    let mut o = String::from("Scene and shot,Take,Circled,Seconds,Timecode,First frame,Frames,Frame rate,Cameras,Note,Problem\r\n");
    for t in takes {
        let i = &t.info;
        let cameras = t.subjects.values().filter(|s| s.kind == "camera").map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ");
        let _ = write!(o, "{}{},{},{},{:.2},{},{},{},{},{},{},{}\r\n", i.scene, i.shot, i.number, if i.rating > 0 { "yes" } else { "" },
                       i.frames as f64 / i.fps, timecode(i.tc, i.fps), i.start, i.frames, i.fps, quoted(&cameras), quoted(&i.note), quoted(&i.flag));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::take::{Recorder, Track};
    use crate::{rig::Pose, stage::Slate};

    fn take() -> TakeFile {
        let mut tr = Track { name: "Camera.001".into(), kind: "camera".into(), ..Default::default() };
        tr.pose(0, Pose::from_wire([1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0]));
        tr.channel(0, "focal", 35.0);
        tr.channel(0, "focus", 2.0);
        tr.channel(500_000, "focus", 4.0);
        let mut t = Recorder { tracks: [("c".into(), tr)].into(), ..Recorder::new("a".into(), 0, 101.0, 4.0) }.finish(&Slate::default(), 1_000_000, 0);
        t.info.note = "=HYPERLINK(\"x\"), she said".into();
        t.info.tc = 3661.5;
        t
    }

    #[test]
    fn usd_has_the_camera_in_its_own_units() {
        let s = usda(&take());
        for want in ["def Xform \"_1A_T01\"", "def Camera \"Camera_001\"", "101: (1, 2, 3),", "105: (1, 0, 0, 0),", "float focalLength = 0.35",
                     "float focusDistance.timeSamples", "103: 4,", "endTimeCode = 105"] {
            assert!(s.contains(want), "{want}\n{s}");
        }
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }

    #[test]
    fn a_note_cannot_run_in_a_spreadsheet() {
        let s = csv(&[&take()]);
        assert!(s.contains("1A,1,,1.25,01:01:01:02,101,5,4,\"Camera.001\",\"'=HYPERLINK(\"\"x\"\"), she said\",\"\""), "{s}");
    }
}
