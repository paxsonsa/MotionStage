//! The shared document, and the diff that replicates it.
//!
//! Code mutates `Stage` however it likes. `diff` works out what changed, so a
//! mutation cannot forget to tell the clients about itself.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub type Id = String;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Stage {
    pub name: String,
    /// Local time of day, in microseconds, at hub time 0. Timecode is this plus the hub clock.
    pub clock: i64,
    pub slate: Slate,
    pub host: Option<Host>,
    pub subjects: BTreeMap<Id, Subject>,
    pub clients: BTreeMap<Id, Client>,
    pub rigs: BTreeMap<Id, Rig>,
    pub views: BTreeMap<Id, View>,
    /// How many devices follow every movement of a subject.
    pub motion: BTreeMap<Id, u32>,
    pub timeline: Timeline,
    pub takes: BTreeMap<Id, Take>,
    /// What happens in a shot, by scene and shot such as `24B`.
    pub titles: BTreeMap<String, String>,
    pub room: Room,
}

/// What the screen in the room shows: a live camera, or a take that somebody put there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    pub subject: Option<Id>,
    pub take: Option<Id>,
    /// Which camera of the take. Nothing means its first.
    pub angle: Option<Id>,
    /// A second take beside it, and how many seconds later that one starts.
    pub other: Option<Id>,
    pub shift: f64,
    /// Seconds into the take at hub time `at`, and how fast it runs: 1, 0 or -1.
    pub t: f64,
    pub at: u64,
    pub speed: f64,
}

/// What the next take will be called.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Slate {
    pub scene: u32,
    pub shot: String,
    pub take: u32,
}

impl Default for Slate {
    fn default() -> Self {
        Self { scene: 1, shot: "A".into(), take: 1 }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Host {
    pub app: String,
    /// What it has open.
    pub file: String,
    pub online: bool,
    pub can: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Subject {
    pub name: String,
    pub kind: String,
    pub handle: u16,
    pub aspect: f64,
    pub channels: BTreeMap<String, Channel>,
    pub marks: BTreeMap<Id, Mark>,
    pub focus: Focus,
}

/// Who pulls focus. The host does the work for everything but `Manual`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FocusMode {
    #[default]
    Manual,
    Auto,
    Track,
    /// Everything is sharp.
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Focus {
    pub mode: FocusMode,
    /// What the host is following, and where that is in the picture.
    pub target: String,
    pub at: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub label: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    /// Values somebody marked, by number.
    pub marks: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mark {
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Client {
    pub name: String,
    pub app: String,
    pub role: String,
    pub online: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Rig {
    pub operator: Option<Id>,
    /// A device that would like to take over.
    pub asking: Option<Id>,
    pub engaged: bool,
    pub scale: f64,
    pub steady: f64,
    pub lock: Lock,
}

impl Default for Rig {
    fn default() -> Self {
        Self { operator: None, asking: None, engaged: false, scale: 1.0, steady: 0.25, lock: Lock::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Lock {
    pub pan: bool,
    pub tilt: bool,
    pub roll: bool,
    pub truck: bool,
    pub boom: bool,
    pub dolly: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub height: u32,
    pub fps: u32,
    pub viewers: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Run {
    Stopped,
    Playing,
    Recording,
}

#[derive(Clone, Debug, Serialize)]
pub struct Timeline {
    pub state: Run,
    pub frame: f64,
    /// Hub time at which `frame` was current.
    pub at: u64,
    pub fps: f64,
    pub start: f64,
    pub end: f64,
    #[serde(rename = "loop")]
    pub looping: bool,
    /// Stop recording when the scene ends.
    pub autocut: bool,
    pub take: Option<Id>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { state: Run::Stopped, frame: 1.0, at: 0, fps: 24.0, start: 1.0, end: 250.0, looping: true, autocut: false, take: None }
    }
}

impl Timeline {
    pub fn current(&self, now: u64) -> f64 {
        match self.state {
            Run::Stopped => self.frame,
            _ => self.frame + now.saturating_sub(self.at) as f64 / 1e6 * self.fps,
        }
    }

    pub fn go(&mut self, state: Run, frame: f64, now: u64) {
        self.state = state;
        self.frame = frame;
        self.at = now;
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Take {
    pub number: u32,
    pub name: String,
    pub scene: u32,
    pub shot: String,
    pub subjects: Vec<Id>,
    pub start: f64,
    pub frames: usize,
    pub fps: f64,
    pub rating: u8,
    pub created: u64,
    /// Seconds since midnight when it started.
    pub tc: f64,
    /// What went wrong while it was recorded, if anything did.
    pub flag: String,
    pub note: String,
    /// It is keyframes in the DCC.
    pub sent: bool,
    pub holes: Vec<Hole>,
    /// The subjects that are cameras, and those that have a movie.
    pub cameras: Vec<Id>,
    pub films: Vec<Id>,
    /// The lens of the first camera when it started.
    pub focal: Option<f64>,
    pub fstop: Option<f64>,
}

/// A place in a take where something is missing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub subject: Id,
    /// Counted from the start of the take.
    pub frame: u32,
    pub why: Why,
    /// The device that had the trouble.
    pub who: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Link,
    Motion,
    Tracking,
}

/// Ops that turn `old` into `new`. Objects recurse, everything else is replaced.
pub fn diff(old: &Value, new: &Value) -> Vec<Value> {
    fn walk(old: &Value, new: &Value, path: &mut Vec<String>, ops: &mut Vec<Value>) {
        match (old, new) {
            (Value::Object(a), Value::Object(b)) => {
                for k in a.keys().filter(|k| !b.contains_key(*k)) {
                    path.push(k.clone());
                    ops.push(json!([path]));
                    path.pop();
                }
                for (k, v) in b {
                    path.push(k.clone());
                    match a.get(k) {
                        Some(prev) => walk(prev, v, path, ops),
                        None => ops.push(json!([path, v])),
                    }
                    path.pop();
                }
            }
            _ if old != new => ops.push(json!([path, new])),
            _ => {}
        }
    }
    let mut ops = Vec::new();
    walk(old, new, &mut Vec::new(), &mut ops);
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(doc: &mut Value, ops: &[Value]) {
        for op in ops {
            let path: Vec<&str> = op[0].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
            let (last, parents) = path.split_last().unwrap();
            let mut at = &mut *doc;
            for p in parents {
                at = &mut at[*p];
            }
            match op.get(1) {
                Some(v) => at[*last] = v.clone(),
                None => {
                    at.as_object_mut().unwrap().remove(*last);
                }
            }
        }
    }

    #[test]
    fn applying_a_diff_reproduces_the_document() {
        let mut a = json!({"x": 1, "gone": {"y": 2}, "deep": {"k": {"v": 1, "w": [1, 2]}}, "n": null});
        let b = json!({"x": 1, "deep": {"k": {"v": 2, "w": [1]}, "new": {}}, "n": {"now": "object"}});
        let ops = diff(&a, &b);
        apply(&mut a, &ops);
        assert_eq!(a, b);
        assert!(diff(&a, &b).is_empty());
    }

    #[test]
    fn a_running_timeline_is_a_clock() {
        let mut t = Timeline::default();
        t.go(Run::Playing, 10.0, 1_000_000);
        assert_eq!(t.current(2_000_000), 34.0);
        t.go(Run::Stopped, 5.0, 0);
        assert_eq!(t.current(9_000_000), 5.0);
    }
}
