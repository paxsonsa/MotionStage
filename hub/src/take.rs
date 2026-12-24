//! Recording, resampling and storing takes.
use crate::rig::Pose;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::film::Film;
use crate::stage::{Hole, Id, Slate, Take};

#[derive(Default)]
pub struct Track {
    pub name: String,
    pub kind: String,
    pub poses: Vec<(u64, Pose)>,
    pub channels: BTreeMap<String, Vec<(u64, f64)>>,
}

impl Track {
    pub fn pose(&mut self, t: u64, p: Pose) {
        let t = self.poses.last().map_or(t, |l| t.max(l.0));
        self.poses.push((t, p));
    }
    pub fn channel(&mut self, t: u64, name: &str, v: f64) {
        self.channels.entry(name.into()).or_default().push((t, v));
    }

    /// Interpolates across short gaps and holds across long ones, so a held
    /// camera does not slowly drift towards its next move.
    fn at<T: Copy>(keys: &[(u64, T)], t: u64, mix: impl Fn(T, T, f64) -> T) -> Option<T> {
        const GAP: u64 = 150_000;
        let i = keys.partition_point(|k| k.0 <= t);
        if i == 0 {
            return keys.first().map(|k| k.1);
        }
        let (t0, a) = keys[i - 1];
        match keys.get(i) {
            Some(&(t1, b)) if t1 - t0 <= GAP => Some(mix(a, b, (t - t0) as f64 / (t1 - t0) as f64)),
            _ => Some(a),
        }
    }
}

pub struct Recorder {
    /// What the take will be called on disk.
    pub id: Id,
    pub t0: u64,
    pub start: f64,
    pub fps: f64,
    pub tc: f64,
    pub flag: String,
    pub holes: Vec<Hole>,
    pub tracks: BTreeMap<Id, Track>,
    pub films: BTreeMap<Id, (String, Film)>,
}

impl Recorder {
    pub fn new(id: Id, t0: u64, start: f64, fps: f64) -> Self {
        Self { id, t0, start, fps, tc: 0.0, flag: String::new(), holes: vec![], tracks: BTreeMap::new(), films: BTreeMap::new() }
    }

    /// Which frame of the take a moment belongs to.
    pub fn frame(&self, t: u64) -> u32 {
        (t.saturating_sub(self.t0) as f64 / 1e6 * self.fps) as u32
    }

    /// Films a camera into a file next to the take.
    pub fn film(&mut self, subject: &str, dir: &Path, number: u32) {
        let stem = stem(number, &self.id);
        let name = format!("{stem}_{}.mp4", self.films.len() + 1);
        // The picture for lists is a file of its own, so listing takes stays quick.
        let still = self.films.is_empty().then(|| dir.join(stem + ".pic"));
        let film = Film::start(dir.join(&name), self.fps, still);
        self.films.insert(subject.into(), (name, film));
    }
}

/// What a take is called unless somebody names it.
pub fn label(scene: u32, shot: &str, number: u32) -> String {
    format!("{scene}{shot}_T{number:02}")
}

/// The id keeps two hubs or two renamed takes from overwriting each other.
fn stem(number: u32, id: &str) -> String {
    format!("take_{number:03}_{id}")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TakeFile {
    pub msp: u32,
    pub id: Id,
    #[serde(flatten)]
    pub info: TakeInfo,
    pub subjects: BTreeMap<Id, TakeTrack>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TakeInfo {
    pub number: u32,
    pub name: String,
    pub start: f64,
    pub frames: usize,
    pub fps: f64,
    #[serde(default)]
    pub rating: u8,
    #[serde(default)]
    pub created: u64,
    #[serde(default = "one")]
    pub scene: u32,
    #[serde(default = "first")]
    pub shot: String,
    #[serde(default)]
    pub tc: f64,
    #[serde(default)]
    pub flag: String,
    #[serde(default)]
    pub note: String,
    /// It is keyframes in the DCC.
    #[serde(default)]
    pub sent: bool,
    #[serde(default)]
    pub holes: Vec<Hole>,
    /// Movies next to this file, by camera.
    #[serde(default)]
    pub films: BTreeMap<Id, String>,
}

// Takes from before there were slates.
fn one() -> u32 {
    1
}
fn first() -> String {
    "A".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TakeTrack {
    pub name: String,
    pub kind: String,
    pub pose: Vec<[f64; 7]>,
    #[serde(default)]
    pub channels: BTreeMap<String, Vec<f64>>,
}

impl TakeTrack {
    pub fn pose_at(&self, i: usize) -> Option<Pose> {
        let v = self.pose.get(i).or(self.pose.last())?;
        Some(Pose::from_wire(v.map(|x| x as f32)))
    }
}

impl Recorder {
    pub fn finish(self, slate: &Slate, now: u64, created: u64) -> TakeFile {
        let secs = now.saturating_sub(self.t0) as f64 / 1e6;
        let frames = (secs * self.fps).floor() as usize + 1;
        let when = |i: usize| self.t0 + (i as f64 / self.fps * 1e6) as u64;
        let round = |v: f64| (v * 1e6).round() / 1e6;
        let subjects = self.tracks.into_iter().map(|(id, tr)| {
            let mut last = None;
            let pose = (0..frames)
                .filter_map(|i| Track::at(&tr.poses, when(i), |a: Pose, b, k| a.mix(&b, k)))
                .map(|mut p| {
                    // Keep neighbouring quaternions in one hemisphere for DCC curves.
                    if last.is_some_and(|l: glam::DQuat| l.dot(p.q) < 0.0) {
                        p.q = -p.q;
                    }
                    last = Some(p.q);
                    [p.p.x, p.p.y, p.p.z, p.q.x, p.q.y, p.q.z, p.q.w].map(round)
                })
                .collect();
            let channels = tr.channels.iter()
                .map(|(n, keys)| {
                    let v = (0..frames).filter_map(|i| Track::at(keys, when(i), |a, b, k| a + (b - a) * k)).map(round);
                    (n.clone(), v.collect())
                })
                .collect();
            (id, TakeTrack { name: tr.name, kind: tr.kind, pose, channels })
        }).collect();
        TakeFile {
            msp: 3, id: self.id,
            info: TakeInfo {
                number: slate.take, name: label(slate.scene, &slate.shot, slate.take), start: self.start, frames,
                fps: self.fps, rating: 0, created, scene: slate.scene, shot: slate.shot.clone(), tc: self.tc, flag: self.flag,
                note: String::new(), sent: false, holes: self.holes, films: BTreeMap::new(),
            },
            subjects,
        }
    }
}

impl TakeFile {
    pub fn summary(&self) -> Take {
        let i = &self.info;
        let first = self.subjects.values().find(|s| s.kind == "camera");
        let lens = |name: &str| first?.channels.get(name)?.first().copied();
        Take {
            number: i.number, name: i.name.clone(), scene: i.scene, shot: i.shot.clone(), tc: i.tc, flag: i.flag.clone(),
            subjects: self.subjects.keys().cloned().collect(), start: i.start, frames: i.frames, fps: i.fps, rating: i.rating,
            created: i.created, note: i.note.clone(), sent: i.sent, holes: i.holes.clone(), films: i.films.keys().cloned().collect(),
            focal: lens("focal"), fstop: lens("fstop"),
            cameras: self.subjects.iter().filter(|s| s.1.kind == "camera").map(|s| s.0.clone()).collect(),
        }
    }

    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(stem(self.info.number, &self.id) + ".mstake")
    }

    /// Where the movies are, in the order of `films` in the shared document.
    pub fn film_paths(&self, dir: &Path) -> Vec<PathBuf> {
        // The name comes from a file somebody could have edited. It must not lead out of the folder.
        self.info.films.values().filter_map(|n| Some(dir.join(Path::new(n).file_name()?))).collect()
    }

    /// Everything on disk that belongs to this take.
    fn files(&self, dir: &Path) -> Vec<PathBuf> {
        let path = self.path(dir);
        [vec![path.with_extension("pic"), path], self.film_paths(dir)].concat()
    }

    /// The number is part of the file name, so a new one moves the file.
    pub fn renumber(&mut self, dir: &Path, number: u32) -> Result<()> {
        let old = self.path(dir);
        self.info.number = number;
        let new = self.path(dir);
        for ext in ["pic", "mstake"] {
            if old != new && old.with_extension(ext).exists() {
                std::fs::rename(old.with_extension(ext), new.with_extension(ext))?;
            }
        }
        Ok(())
    }

    /// Written to a temporary file first: a crash leaves the old take intact.
    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let path = self.path(dir);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?).with_context(|| format!("cannot write {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// The first picture of the take, as one H.264 keyframe.
    pub fn thumb(&self, dir: &Path) -> Option<Vec<u8>> {
        std::fs::read(self.path(dir).with_extension("pic")).ok()
    }

    /// Dropped takes go to a `trash` folder next to the others, not away.
    pub fn trash(&self, dir: &Path) -> Result<()> {
        let bin = dir.join("trash");
        std::fs::create_dir_all(&bin)?;
        self.shift(dir, &bin)
    }

    pub fn restore(&self, dir: &Path) -> Result<()> {
        self.shift(&dir.join("trash"), dir)
    }

    fn shift(&self, from: &Path, to: &Path) -> Result<()> {
        for path in self.files(from) {
            if path.exists() {
                std::fs::rename(&path, to.join(path.file_name().unwrap()))?;
            }
        }
        Ok(())
    }
}

pub fn load_all(dir: &Path) -> Vec<TakeFile> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mstake"))
        .filter_map(|p| match std::fs::read(&p).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice(&b)?)) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("motionstage: skipping {}: {e}", p.display());
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec3};

    fn p(x: f64) -> Pose {
        Pose { p: DVec3::new(x, 0.0, 0.0), q: DQuat::IDENTITY }
    }

    #[test]
    fn takes_are_resampled_onto_timeline_frames() {
        let mut tr = Track::default();
        // 60 Hz samples of x = t, for one second.
        for i in 0..=60u64 {
            tr.pose(1_000_000 + i * 16_667, p(i as f64 * 0.016667));
        }
        tr.channel(1_000_000, "focal", 35.0);
        tr.channel(1_500_000, "focal", 50.0);
        let rec = Recorder { tracks: [("cam".to_string(), tr)].into(), ..Recorder::new("a".into(), 1_000_000, 101.0, 24.0) };
        let take = rec.finish(&Slate { scene: 24, shot: "B".into(), take: 7 }, 2_000_000, 0);
        assert_eq!(take.info.name, "24B_T07");
        assert_eq!(take.info.frames, 25);
        let t = &take.subjects["cam"];
        assert_eq!(t.pose.len(), 25);
        for (i, v) in t.pose.iter().enumerate() {
            assert!((v[0] - i as f64 / 24.0).abs() < 1e-3, "{i} {v:?}");
        }
        assert_eq!(t.channels["focal"][11], 35.0);
        assert_eq!(t.channels["focal"][12], 50.0);
    }

    #[test]
    fn a_hold_does_not_drift() {
        let mut tr = Track::default();
        tr.pose(0, p(0.0));
        tr.pose(1_000_000, p(1.0));
        let rec = Recorder { tracks: [("c".to_string(), tr)].into(), ..Recorder::new("a".into(), 0, 1.0, 10.0) };
        let t = rec.finish(&Slate::default(), 1_000_000, 0);
        assert_eq!(t.subjects["c"].pose[9][0], 0.0);
        assert_eq!(t.subjects["c"].pose[10][0], 1.0);
    }

    #[test]
    fn takes_survive_disk_and_the_trash() {
        let dir = std::env::temp_dir().join(format!("mstake-{}", std::process::id()));
        let rec = Recorder { tracks: [("c".to_string(), Track::default())].into(), ..Recorder::new("abc".into(), 0, 1.0, 24.0) };
        let mut t = rec.finish(&Slate::default(), 0, 0);
        t.info.films.insert("c".into(), "../take_001_abc_1.mp4".into());
        t.save(&dir).unwrap();
        std::fs::write(dir.join("take_001_abc_1.mp4"), b"movie").unwrap();
        std::fs::write(dir.join("take_001_abc.pic"), b"picture").unwrap();
        assert_eq!(t.thumb(&dir).unwrap(), b"picture");
        std::fs::write(dir.join("junk.mstake"), b"{").unwrap();
        assert_eq!(load_all(&dir).len(), 1);
        t.renumber(&dir, 7).unwrap();
        assert!(dir.join("take_007_abc.mstake").exists() && t.thumb(&dir).is_some());
        t.trash(&dir).unwrap();
        assert_eq!(load_all(&dir).len(), 0);
        assert_eq!(dir.join("trash").read_dir().unwrap().count(), 3);
        t.restore(&dir).unwrap();
        assert_eq!((load_all(&dir).len(), t.film_paths(&dir)[0].exists()), (1, true));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
