//! The hub: one lock around all state, one place where every call is handled.
use bytes::Bytes;
use glam::DVec3;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{oneshot, Notify};

use crate::identity::{random_id, Identity};
use crate::outbox::Outbox;
use crate::rig::{Pose, RigState, Tuning};
use crate::signal::Signals;
use crate::stage::*;
use crate::take::{load_all, Recorder, TakeFile, Track};
use crate::video::{Encoder, Raw};
use crate::wire::{self, PoseSample};

#[path = "desk.rs"]
mod desk;

/// How long an operator keeps their subject after the link drops.
const GRACE_US: u64 = 10_000_000;
const VIEW_POSE_US: u64 = 50_000;
/// A live camera that sends nothing for this long leaves a hole in the take.
const GAP_US: u64 = 400_000;
const DAY_US: i64 = 86_400_000_000;
/// Movies are at least this tall. They are taller when somebody watches a larger picture.
const FILM_HEIGHT: u32 = 720;
/// Shot descriptions, next to the takes.
const TITLES: &str = "shots.json";

#[derive(Debug)]
pub struct Fail(pub &'static str, pub String);
pub type Reply = Result<Value, Fail>;

fn fail<T>(code: &'static str, m: impl Into<String>) -> Result<T, Fail> {
    Err(Fail(code, m.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// A phone or tablet.
    Device,
    /// The DCC.
    Host,
    /// The hub page, in a browser on this computer. It may do what somebody in charge of the stage may.
    Desk,
}

struct Conn {
    out: Arc<Outbox>,
    role: Role,
    /// Distinguishes this connection from an older one with the same id.
    epoch: u64,
    viewing: BTreeMap<Id, (u32, u32)>,
    /// Subjects whose every movement it wants, usually to move something real.
    following: BTreeSet<Id>,
    last_seq: Option<u32>,
    /// Hub time minus device time, estimated from the fastest samples.
    offset: Option<(i64, u64)>,
    /// When this device last heard where a camera is, and where that was.
    shown: HashMap<u16, (u64, Pose)>,
    last_pose: u64,
}

/// A channel on its way to a value.
struct Move {
    from: f64,
    to: f64,
    t0: u64,
    us: f64,
    log: bool,
}

impl Move {
    /// The value now, and whether it has arrived. Lenses travel evenly along their engraved, logarithmic scale.
    fn at(&self, now: u64) -> (f64, bool) {
        let k = (now.saturating_sub(self.t0) as f64 / self.us).min(1.0);
        if k >= 1.0 {
            return (self.to, true);
        }
        let e = k * k * (3.0 - 2.0 * k);
        match self.log {
            true => ((self.from.ln() + (self.to.ln() - self.from.ln()) * e).exp(), false),
            false => (self.from + (self.to - self.from) * e, false),
        }
    }
}

/// The encoder for one camera and one kind of viewer. The hub page has its own, or a phone with bad Wi-Fi
/// would spoil the picture on the page, and the page would keep the encoder from easing off for the phone.
struct Stream {
    encoder: Encoder,
    /// When the next picture is due, for viewers who want fewer than the host sends.
    due: u64,
}

/// Where everything was before somebody played a take.
struct Before {
    frame: f64,
    subjects: HashMap<Id, (Pose, Vec<(String, f64)>)>,
}

struct Core {
    stage: Stage,
    sent: Value,
    rev: u64,
    conns: HashMap<Id, Conn>,
    gone: HashMap<Id, u64>,
    host: Option<Id>,
    rigs: HashMap<Id, RigState>,
    poses: HashMap<Id, Pose>,
    marks: HashMap<(Id, Id), (Pose, Vec<(String, f64)>)>,
    next_handle: u16,
    seq: u32,
    forwards: HashMap<u64, (Id, u64, Value)>,
    next_forward: u64,
    epoch: u64,
    /// The height and rate each kind of viewer wants from a camera.
    sizes: HashMap<(Id, Role), (u32, u32)>,
    encoders: HashMap<(Id, Role), Stream>,
    recorder: Option<Recorder>,
    files: HashMap<Id, TakeFile>,
    /// Dropped takes, in case somebody wants one back.
    dropped: HashMap<Id, TakeFile>,
    /// Movies that are being finished.
    finishing: usize,
    takes_dir: PathBuf,
    review_frame: Option<i64>,
    before: Option<Before>,
    moves: HashMap<(Id, String), Move>,
    signals: Signals,
    /// Devices that get small pictures because their link is bad.
    small: Vec<Id>,
    /// See `Settings::picture`.
    picture: u8,
    /// Devices without a code, waiting for a yes: their name and where to send the answer.
    asks: BTreeMap<Id, (String, oneshot::Sender<bool>)>,
    /// The camera a device gets when it arrives.
    promised: HashMap<Id, Id>,
    /// The name of the open file. The stage may have its own.
    file: String,
    hub: Weak<Hub>,
}

pub struct Hub {
    core: Mutex<Core>,
    pub identity: Identity,
    dirty: AtomicBool,
    flush: Notify,
    work: Notify,
    t0: Instant,
    /// Somebody stopped the hub from its page.
    pub quit: Notify,
    pub on_name: Mutex<Option<Box<dyn Fn(&str, &str) + Send>>>,
}

impl Hub {
    pub fn new(name: String, identity: Identity, takes_dir: PathBuf, utc_offset: i64) -> Arc<Self> {
        let utc = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64);
        let clock = (utc + utc_offset * 1_000_000).rem_euclid(DAY_US);
        let file = name;
        let name = identity.settings().name.clone().unwrap_or_else(|| file.clone());
        let picture = identity.settings().picture;
        let stage = Stage { name, clock, ..Default::default() };
        let mut core = Core {
            sent: serde_json::to_value(&stage).unwrap(),
            stage, rev: 0, conns: HashMap::new(), gone: HashMap::new(), host: None, rigs: HashMap::new(),
            poses: HashMap::new(), marks: HashMap::new(), next_handle: 1, seq: 0, forwards: HashMap::new(),
            next_forward: 1, epoch: 0, sizes: HashMap::new(), encoders: HashMap::new(), recorder: None, files: HashMap::new(),
            dropped: HashMap::new(), finishing: 0, takes_dir, review_frame: None, before: None, moves: HashMap::new(),
            signals: Signals::default(), small: vec![], picture, asks: BTreeMap::new(), promised: HashMap::new(), file, hub: Weak::new(),
        };
        core.load_takes();
        Arc::new_cyclic(|me| {
            core.hub = me.clone();
            Self {
                core: Mutex::new(core), identity, dirty: AtomicBool::new(false), flush: Notify::new(), work: Notify::new(),
                t0: Instant::now(), quit: Notify::new(), on_name: Mutex::new(None),
            }
        })
    }

    pub fn now(&self) -> u64 {
        self.t0.elapsed().as_micros() as u64 + 1
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        // A panic in one handler must not take the whole session down.
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn touch(&self) {
        self.dirty.store(true, Ordering::Relaxed);
        self.flush.notify_one();
        self.work.notify_one();
    }

    pub fn stage(&self) -> Stage {
        self.lock().stage.clone()
    }

    // ---- connections -------------------------------------------------------

    /// Returns the connection epoch and the welcome message.
    pub fn join(&self, id: &str, hello: &Value, role: Role, out: Arc<Outbox>, extra: Value) -> Result<u64, Fail> {
        let now = self.now();
        let host = role == Role::Host;
        let mut c = self.lock();
        if host {
            if let Some(h) = c.host.clone().filter(|h| h != id && c.conns.contains_key(h)) {
                let name = c.stage.clients.get(&h).map(|c| c.app.clone()).unwrap_or_default();
                return fail("host_taken", format!("{name} is already hosting this stage"));
            }
            c.host = Some(id.into());
        }
        if let Some(old) = c.conns.remove(id) {
            old.out.close();
            c.count_viewers(); // the new link has not asked for anything yet
        }
        c.gone.remove(id);
        c.epoch += 1;
        let epoch = c.epoch;
        let text = |k: &str, or: &str| {
            hello[k].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(or).chars().take(80).collect::<String>()
        };
        // The page is a view of the hub itself. Nobody on the stage needs to know that it is open.
        if role != Role::Desk {
            c.stage.clients.insert(id.into(), Client {
                name: text("name", "Unnamed device"), app: text("app", ""),
                role: if host { "host" } else { "device" }.into(), online: true,
            });
        }
        if host {
            c.stage.host = Some(Host { app: text("app", "Host"), file: String::new(), online: true, can: vec![] });
        }
        if let Some(s) = c.promised.remove(id).filter(|s| c.stage.subjects.contains_key(s)) {
            if c.stage.rigs.get(&s).is_none_or(|r| r.operator.is_none()) {
                c.grab(id, &s, now);
            }
        }
        if let Some(r) = c.rig_of(id).and_then(|s| c.rigs.get_mut(&s)) {
            r.forget_device(now);
        }
        // Everyone else hears about it as a patch, the newcomer in the welcome.
        c.flush();
        let mut w = json!({"t": "welcome", "client": id, "hub": self.identity.id, "version": env!("CARGO_PKG_VERSION"), "now": self.now(),
                           "rev": c.rev, "stage": c.sent});
        w.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        out.control(wire::json(&w));
        c.conns.insert(id.into(), Conn {
            out, role, epoch, viewing: BTreeMap::new(), following: BTreeSet::new(), last_seq: None, offset: None, shown: HashMap::new(), last_pose: 0,
        });
        self.tell_desks(&mut c);
        self.work.notify_one();
        Ok(epoch)
    }

    pub fn leave(&self, id: &str, epoch: u64) {
        let now = self.now();
        let mut c = self.lock();
        if c.conns.get(id).map(|k| k.epoch) != Some(epoch) {
            return; // already replaced by a newer connection
        }
        if c.conns.remove(id).is_some_and(|k| k.role == Role::Desk) {
            c.count_viewers();
            drop(c);
            return self.touch();
        }
        c.gone.insert(id.into(), now);
        if let Some(k) = c.stage.clients.get_mut(id) {
            k.online = false;
        }
        c.stage.rigs.values_mut().filter(|r| r.asking.as_deref() == Some(id)).for_each(|r| r.asking = None);
        if let Some(s) = c.rig_of(id).filter(|s| c.stage.rigs[s].engaged) {
            c.flag("Link lost", now);
            c.hole(&s, id, Why::Link, now);
        }
        if let Some(r) = c.rig_of(id).and_then(|s| c.rigs.get_mut(&s)) {
            // No thumb on the stick any more.
            (r.drive, r.turn) = (DVec3::ZERO, 0.0);
        }
        if c.host.as_deref() == Some(id) {
            if let Some(h) = &mut c.stage.host {
                h.online = false;
            }
            let stuck: Vec<_> = c.forwards.drain().map(|f| f.1).collect();
            for (who, call, _) in stuck {
                c.reply(&who, call, fail("no_host", "The host disconnected"));
            }
        }
        c.count_viewers();
        self.tell_desks(&mut c);
        drop(c);
        self.touch();
    }

    /// Finish anything that would be lost if the process ended now.
    pub fn shutdown(&self) {
        let now = self.now();
        let mut c = self.lock();
        if c.recorder.is_some() {
            if let Err(e) = c.cut(now) {
                eprintln!("motionstage: could not save the running take: {}", e.1);
            }
        }
        drop(c);
        // The movies are written by their own threads. Hosts give us three seconds.
        for _ in 0..200 {
            if self.lock().finishing == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // ---- messages ----------------------------------------------------------

    pub fn message(&self, id: &str, epoch: u64, m: &Value) {
        match m["t"].as_str() {
            Some("ping") => {
                let c = self.lock();
                if let Some(k) = c.conns.get(id) {
                    k.out.control(wire::json(&json!({"t": "pong", "at": m["at"], "now": self.now()})));
                }
            }
            Some("call") => self.call(id, epoch, m),
            Some("ret") => {
                let mut c = self.lock();
                let known = m["id"].as_u64().filter(|_| c.host.as_deref() == Some(id));
                if let Some((who, call, tracked)) = known.and_then(|n| c.forwards.remove(&n)) {
                    if let Some(s) = tracked.as_str().filter(|_| m["r"]["hit"] == true).and_then(|s| c.stage.subjects.get_mut(s)) {
                        s.focus = Focus { mode: FocusMode::Track, target: m["r"]["name"].as_str().unwrap_or("").into(), at: None };
                    }
                    if let (Some(take), true) = (tracked["bake"].as_str(), m["ok"] == true) {
                        c.sent(take);
                    }
                    let mut back = m.clone();
                    back["id"] = json!(call);
                    c.flush();
                    if let Some(k) = c.conns.get(&who) {
                        k.out.control(wire::json(&back));
                    }
                }
            }
            _ => {}
        }
    }

    fn call(&self, id: &str, epoch: u64, m: &Value) {
        let (method, p, call) = (m["m"].as_str().unwrap_or(""), &m["p"], m["id"].as_u64());
        let mut c = self.lock();
        let Some(role) = c.conns.get(id).filter(|k| k.epoch == epoch).map(|k| k.role) else { return };
        if method.starts_with("host.") {
            match c.host.clone().and_then(|h| c.conns.get(&h).map(|k| k.out.clone())) {
                Some(out) => {
                    if let (true, Some(s)) = (method == "host.track", p["subject"].as_str()) {
                        if let Err(e) = c.may_touch(id, role, s) {
                            return c.reply(id, call.unwrap_or(0), Err(e));
                        }
                    }
                    let n = c.next_forward;
                    c.next_forward += 1;
                    let mut fwd = json!({"t": "call", "m": method, "p": p, "from": id});
                    if let Some(call) = call {
                        fwd["id"] = json!(n);
                        let tracked = match method {
                            "host.track" => p["subject"].clone(),
                            "host.bake" => json!({"bake": p["take"]}),
                            _ => Value::Null,
                        };
                        c.forwards.insert(n, (id.into(), call, tracked));
                    }
                    out.control(wire::json(&fwd));
                }
                None => {
                    if let Some(call) = call {
                        c.reply(id, call, fail("no_host", "No DCC is connected to this stage"));
                    }
                }
            }
            return;
        }
        if method == "take.export" && role != Role::Device {
            return self.export(c, id, call, p); // answers by itself when the files are written
        }
        let r = match method.starts_with("hub.") || method == "join.answer" {
            true if role != Role::Device => self.manage(&mut c, method, p),
            _ => c.handle(id, role, method, p, self.now()),
        };
        let renamed = matches!(method, "stage.publish" | "hub.set") && r.is_ok();
        if role != Role::Device {
            self.tell_desks(&mut c);
        }
        let names = (c.stage.name.clone(), c.stage.host.as_ref().map(|h| h.app.clone()).unwrap_or_default());
        match call {
            Some(call) => {
                c.flush();
                c.reply(id, call, r);
                drop(c);
                self.work.notify_one();
            }
            None => {
                drop(c);
                self.touch();
            }
        }
        if renamed {
            if let Some(f) = &*self.on_name.lock().unwrap() {
                f(&names.0, &names.1);
            }
        }
    }

    // ---- motion ------------------------------------------------------------

    pub fn pose(&self, id: &str, s: PoseSample) {
        let now = self.now();
        let mut c = self.lock();
        let Some(k) = c.conns.get_mut(id) else { return };
        if k.role == Role::Host {
            let subject = c.stage.subjects.iter().find(|x| x.1.handle == s.handle).map(|x| x.0.clone());
            if let Some(subject) = subject {
                c.host_moved(&subject, Pose::from_wire(s.pose), now);
            }
            return;
        }
        if k.last_seq.is_some_and(|l| s.seq.wrapping_sub(l) as i32 <= 0) {
            return;
        }
        let skipped = k.last_seq.replace(s.seq).map_or(0, |l| s.seq.wrapping_sub(l) - 1);
        // The smallest delay ever seen is the clock offset. Let it creep up
        // slowly so that drifting clocks do not freeze it.
        let raw = now as i64 - s.t as i64;
        let offset = match k.offset {
            Some((o, at)) => raw.min(o + (now - at) as i64 / 5000),
            None => raw,
        };
        k.offset = Some((offset, now));
        let t = (s.t as i64 + offset).clamp(0, now as i64) as u64;
        let quiet = now - std::mem::replace(&mut k.last_pose, now);
        let signal = c.signals.of(id);
        signal.motion(skipped);
        signal.silent = false;
        let Some(subject) = c.rig_of(id) else { return };
        if quiet > GAP_US && c.recorder.as_ref().is_some_and(|r| now - r.t0 > quiet) && c.stage.rigs[&subject].engaged {
            c.flag("Motion dropped out", now);
            c.hole(&subject, id, Why::Motion, now - quiet);
        }
        let out = c.rigs.get_mut(&subject).and_then(|r| r.sample(Pose::from_wire(s.pose), t));
        if let Some(out) = out {
            c.emit(&subject, out, s.t, t, now);
        }
    }

    // ---- video -------------------------------------------------------------

    pub fn pixels(self: &Arc<Self>, id: &str, raw: Raw) {
        let mut c = self.lock();
        if c.host.as_deref() != Some(id) {
            return;
        }
        let Some(subject) = c.stage.subjects.iter().find(|s| s.1.handle == raw.head.handle).map(|s| s.0.clone()) else {
            return;
        };
        let now = self.now();
        // When the operator held the device where this picture was taken from.
        let taken = c.stage.rigs.get(&subject).and_then(|r| r.operator.as_ref()).and_then(|o| c.conns.get(o)?.offset)
            .filter(|_| raw.head.t != 0).map_or(now, |(offset, _)| (raw.head.t as i64 + offset).clamp(0, now as i64) as u64);
        if raw.head.t != 0 {
            c.signals.host_took(((now - taken) / 1000) as u32);
        }
        let raw = Arc::new(raw);
        if let Some(r) = &mut c.recorder {
            let frame = r.frame(taken);
            if let Some((_, film)) = r.films.get_mut(&subject).filter(|_| taken >= r.t0) {
                film.add(&raw, frame);
            }
        }
        for role in [Role::Device, Role::Desk] {
            let key = (subject.clone(), role);
            let Some(&(height, fps)) = c.sizes.get(&key) else { continue };
            let paces: Vec<_> = c.viewers(&subject, role).map(|k| k.out.pace(raw.head.handle)).collect();
            let stream = c.encoders.entry(key).or_insert_with(|| {
                let (hub, subject) = (Arc::downgrade(self), subject.clone());
                let encoder = Encoder::spawn(move |head, key, nals| {
                    if let Some(hub) = hub.upgrade() {
                        hub.deliver(&subject, role, wire::video(head.handle, key, head.w, head.h, head.t, nals), head.handle, key);
                    }
                });
                Stream { encoder, due: 0 }
            });
            if paces.iter().any(|p| p.ease) {
                stream.encoder.ease();
            }
            let period = 1_000_000 / fps.max(1) as u64;
            // Nobody could use this one yet, or they want fewer. The next will be newer.
            if paces.iter().all(|p| p.full) || now + period / 3 < stream.due {
                continue;
            }
            stream.due = (stream.due + period).max(now);
            stream.encoder.submit(raw.clone(), fps, height);
        }
    }

    fn deliver(&self, subject: &str, role: Role, frame: Bytes, handle: u16, key: bool) {
        let c = self.lock();
        let mut behind = false;
        for k in c.viewers(subject, role) {
            behind |= k.out.video(handle, key, frame.clone());
        }
        if let Some(e) = c.encoders.get(&(subject.into(), role)).filter(|_| behind) {
            e.encoder.want_key();
        }
    }

    // ---- background work ---------------------------------------------------

    /// Coalesces patches from dials and sticks to about 60 per second.
    pub async fn run_flush(self: Arc<Self>) {
        loop {
            self.flush.notified().await;
            if self.dirty.swap(false, Ordering::Relaxed) {
                self.lock().flush();
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
    }

    pub async fn run_engine(self: Arc<Self>) {
        let mut last = self.now();
        let mut chores = last;
        loop {
            let busy = {
                let now = self.now();
                let mut c = self.lock();
                let dt = (now - last) as f64 / 1e6;
                last = now;
                let mut busy = false;
                let driven: Vec<Id> = c.rigs.iter().filter(|r| r.1.driving()).map(|r| r.0.clone()).collect();
                for s in driven {
                    busy = true;
                    if let Some(p) = c.rigs.get_mut(&s).and_then(|r| r.tick(dt.min(0.05), now)) {
                        c.emit(&s, p, 0, now, now);
                    }
                }
                let moved = c.run_moves(now);
                busy |= moved;
                busy |= c.run_timeline(now);
                // Counted from when it was due, so that a second is a second in the signal history.
                if now - chores >= 1_000_000 {
                    chores = if now - chores > 5_000_000 { now } else { chores + 1_000_000 };
                    c.chores(now);
                    self.tell_desks(&mut c);
                }
                if moved || c.stale() {
                    self.dirty.store(true, Ordering::Relaxed);
                    self.flush.notify_one();
                }
                busy
            };
            if busy {
                tokio::time::sleep(Duration::from_millis(8)).await;
            } else {
                let _ = tokio::time::timeout(Duration::from_millis(500), self.work.notified()).await;
                last = self.now();
            }
        }
    }
}

fn need<'a>(p: &'a Value, k: &str) -> Result<&'a str, Fail> {
    p[k].as_str().ok_or_else(|| Fail("bad_request", format!("`{k}` is missing")))
}

impl Core {
    fn reply(&self, id: &str, call: u64, r: Reply) {
        let m = match r {
            Ok(r) => json!({"t": "ret", "id": call, "ok": true, "r": r}),
            Err(Fail(code, m)) => json!({"t": "ret", "id": call, "ok": false, "code": code, "message": m}),
        };
        if let Some(k) = self.conns.get(id) {
            k.out.control(wire::json(&m));
        }
    }

    fn flush(&mut self) {
        let new = serde_json::to_value(&self.stage).unwrap();
        let ops = diff(&self.sent, &new);
        if ops.is_empty() {
            return;
        }
        self.sent = new;
        self.rev += 1;
        let b = wire::json(&json!({"t": "patch", "rev": self.rev, "ops": ops}));
        for k in self.conns.values() {
            k.out.control(b.clone());
        }
    }

    /// Cheap check used by the engine, which changes few fields.
    fn stale(&self) -> bool {
        let t = &self.sent["timeline"];
        t["frame"] != json!(self.stage.timeline.frame) || t["state"] != json!(self.stage.timeline.state)
            || self.sent["clients"].as_object().map(Map::len) != Some(self.stage.clients.len())
            || self.review_frame.is_some()
            || self.sent["takes"].as_object().map(Map::len) != Some(self.stage.takes.len())
    }

    fn rig_of(&self, client: &str) -> Option<Id> {
        self.stage.rigs.iter().find(|r| r.1.operator.as_deref() == Some(client)).map(|r| r.0.clone())
    }

    fn who(&self, client: &str) -> String {
        self.stage.clients.get(client).map_or("Another device".into(), |c| c.name.clone())
    }

    fn subject(&self, p: &Value) -> Result<Id, Fail> {
        let s = need(p, "subject")?;
        match self.stage.subjects.contains_key(s) {
            true => Ok(s.into()),
            false => fail("not_found", "That subject is no longer on the stage"),
        }
    }

    /// Send a subject pose to the host and everyone watching, and record it.
    fn emit(&mut self, subject: &str, pose: Pose, device_t: u64, t: u64, now: u64) {
        let Some(handle) = self.stage.subjects.get(subject).map(|s| s.handle) else { return };
        self.poses.insert(subject.into(), pose);
        self.seq = self.seq.wrapping_add(1);
        let b = PoseSample { handle, flags: 0, seq: self.seq, t: device_t, pose: pose.wire() }.encode();
        self.conns.values().filter(|k| k.role == Role::Host).for_each(|k| k.out.pose(handle, b));
        self.show(subject, t, now);
        if let Some(tr) = self.recorder.as_mut().and_then(|r| r.tracks.get_mut(subject)) {
            tr.pose(t, pose);
        }
    }

    /// Tell everyone who sees this camera where it is. They read it off, so a few times a second is plenty.
    /// A machine that follows it gets every movement, with the hub time `t` it happened at.
    /// Once a second it goes out again, because it may have been lost on the way.
    fn show(&mut self, subject: &str, t: u64, now: u64) {
        let (Some(s), Some(&pose)) = (self.stage.subjects.get(subject), self.poses.get(subject)) else { return };
        for k in self.conns.values_mut() {
            let follows = k.following.contains(subject);
            if !follows && !k.viewing.contains_key(subject) {
                continue;
            }
            let wait = match k.shown.get(&s.handle) {
                Some((_, p)) if *p == pose => 900_000,
                Some(_) if !follows => VIEW_POSE_US,
                _ => 0,
            };
            if now - k.shown.get(&s.handle).map_or(0, |x| x.0) >= wait {
                k.shown.insert(s.handle, (now, pose));
                self.seq = self.seq.wrapping_add(1);
                let t = if follows { t } else { 0 };
                k.out.pose(s.handle, PoseSample { handle: s.handle, flags: 0, seq: self.seq, t, pose: pose.wire() }.encode());
            }
        }
    }

    fn host_moved(&mut self, subject: &str, pose: Pose, now: u64) {
        match self.rigs.get_mut(subject) {
            Some(r) if r.engaged => return,
            Some(r) => r.place(pose),
            None => {}
        }
        self.poses.insert(subject.into(), pose);
        self.show(subject, now, now);
        // Without poses so far, only its values are in the take, and it moves by its own animation.
        if let Some(tr) = self.recorder.as_mut().and_then(|r| r.tracks.get_mut(subject)).filter(|t| !t.poses.is_empty()) {
            tr.pose(now, pose);
        }
    }

    fn set_channel(&mut self, subject: &str, name: &str, v: f64, now: u64) -> Result<(), Fail> {
        let Some(ch) = self.stage.subjects.get_mut(subject).and_then(|s| s.channels.get_mut(name)) else {
            return fail("not_found", format!("No channel called {name}"));
        };
        if !v.is_finite() {
            return fail("bad_request", "Channel values must be finite numbers");
        }
        let was = ch.value;
        ch.value = if ch.max > ch.min { v.clamp(ch.min, ch.max) } else { v };
        let v = ch.value;
        if let Some(rec) = &mut self.recorder {
            // Nobody is moving it, but its value belongs in the take. It gets a track without poses.
            let s = &self.stage.subjects[subject];
            let tr = rec.tracks.entry(subject.into())
                .or_insert_with(|| Track { name: s.name.clone(), kind: s.kind.clone(), ..Default::default() });
            if !tr.channels.contains_key(name) {
                tr.channel(rec.t0, name, was);
            }
            tr.channel(now, name, v);
        }
        Ok(())
    }

    fn track(&mut self, subject: &str, now: u64) {
        let (Some(rec), Some(s)) = (&mut self.recorder, self.stage.subjects.get(subject)) else { return };
        let tr = rec.tracks.entry(subject.into())
            .or_insert_with(|| Track { name: s.name.clone(), kind: s.kind.clone(), ..Default::default() });
        if tr.poses.is_empty() {
            tr.pose(now, self.poses.get(subject).copied().unwrap_or_default());
            for (n, ch) in &s.channels {
                tr.channel(now, n, ch.value);
            }
        }
    }

    /// Note a problem on the running take. The first one says enough.
    fn flag(&mut self, what: &str, now: u64) {
        let f = self.stage.timeline.current(now).floor();
        if let Some(r) = self.recorder.as_mut().filter(|r| r.flag.is_empty()) {
            r.flag = format!("{what} at {f:.0}");
        }
    }

    fn hole(&mut self, subject: &str, device: &str, why: Why, at: u64) {
        let who = self.who(device);
        if let Some(r) = self.recorder.as_mut().filter(|r| r.holes.len() < 200) {
            r.holes.push(Hole { subject: subject.into(), frame: r.frame(at), why, who });
        }
    }

    fn grab(&mut self, id: &str, s: &str, now: u64) {
        self.release(id);
        let rig = self.stage.rigs.entry(s.into()).or_default();
        rig.operator = Some(id.into());
        (rig.engaged, rig.asking) = (false, None);
        let tuning = Tuning { scale: rig.scale, steady: rig.steady, lock: rig.lock };
        let at = self.poses.get(s).copied().unwrap_or_default();
        self.rigs.insert(s.into(), RigState::new(at, tuning));
        self.track(s, now);
    }

    /// A device took the focus ring in hand.
    fn by_hand(&mut self, subject: &str, channel: &str, host: bool) {
        if let Some(s) = self.stage.subjects.get_mut(subject).filter(|_| channel == "focus" && !host) {
            s.focus = Focus::default();
        }
    }

    fn values(&self, subject: &str) -> Vec<(String, f64)> {
        self.stage.subjects.get(subject).map_or(vec![], |s| s.channels.iter().map(|c| (c.0.clone(), c.1.value)).collect())
    }

    fn release(&mut self, client: &str) {
        for (s, rig) in self.stage.rigs.iter_mut().filter(|r| r.1.operator.as_deref() == Some(client)) {
            rig.operator = None;
            rig.engaged = false;
            self.rigs.remove(s);
        }
    }

    fn viewers<'a>(&'a self, subject: &'a str, role: Role) -> impl Iterator<Item = &'a Conn> {
        self.conns.values().filter(move |k| k.role == role && k.viewing.contains_key(subject))
    }

    fn count_viewers(&mut self) {
        let mut views: BTreeMap<Id, View> = BTreeMap::new();
        let mut want = |s: &Id, height: u32, fps: u32, viewers: u32| {
            let v = views.entry(s.clone()).or_insert(View { height: 0, fps: 0, viewers: 0 });
            (v.height, v.fps, v.viewers) = (v.height.max(height), v.fps.max(fps), v.viewers + viewers);
        };
        self.sizes.clear();
        for (id, k) in &self.conns {
            let (tallest, fastest) = match (k.role, self.small.contains(id), self.picture) {
                (Role::Device, true, _) | (Role::Device, _, 2..) => (360, 24),
                (Role::Device, _, 1) => (540, 30),
                _ => (u32::MAX, u32::MAX),
            };
            for (s, (height, fps)) in &k.viewing {
                let (height, fps) = (*height.min(&tallest), *fps.min(&fastest));
                let size = self.sizes.entry((s.clone(), k.role)).or_default();
                *size = (size.0.max(height), size.1.max(fps));
                want(s, height, fps, 1);
            }
        }
        // Takes are filmed whether or not anybody watches.
        if let Some(r) = &self.recorder {
            r.films.keys().for_each(|s| want(s, FILM_HEIGHT, r.fps.ceil() as u32, 0));
        }
        self.encoders.retain(|k, _| self.sizes.contains_key(k));
        self.stage.views = views;
        self.stage.motion.clear();
        for s in self.conns.values().flat_map(|k| &k.following) {
            *self.stage.motion.entry(s.clone()).or_default() += 1;
        }
    }

    fn handle(&mut self, id: &str, role: Role, method: &str, p: &Value, now: u64) -> Reply {
        let host = role == Role::Host;
        let mine = |c: &Core| c.rig_of(id).ok_or(Fail("denied", "You are not operating anything".into()));
        match method {
            "rig.grab" => {
                let s = self.subject(p)?;
                let was = self.stage.rigs.get(&s).and_then(|r| r.operator.clone());
                if let Some(op) = was.filter(|o| o != id) {
                    let name = &self.stage.subjects[&s].name;
                    return fail("busy", format!("{} is operating {name}", self.who(&op)));
                }
                if self.rig_of(id).as_ref() != Some(&s) {
                    self.grab(id, &s, now);
                }
                Ok(json!({}))
            }
            "rig.release" => {
                // Whoever was waiting for it gets it.
                let next = self.rig_of(id).and_then(|s| Some((self.stage.rigs[&s].asking.clone()?, s)));
                self.release(id);
                if let Some((who, s)) = next {
                    self.grab(&who, &s, now);
                }
                Ok(json!({}))
            }
            "rig.ask" => {
                let s = self.subject(p)?;
                let holder = self.stage.rigs.get(&s).and_then(|r| r.operator.clone());
                match holder.filter(|h| h != id) {
                    // Nobody is there to say no.
                    Some(h) if self.conns.contains_key(&h) => self.stage.rigs.get_mut(&s).unwrap().asking = Some(id.into()),
                    Some(_) if self.recorder.is_some() => return fail("busy", "A take is running"),
                    Some(h) => {
                        self.release(&h);
                        self.grab(id, &s, now);
                    }
                    None => return self.handle(id, role, "rig.grab", p, now),
                }
                Ok(json!({}))
            }
            "rig.answer" => {
                let s = mine(self)?;
                let Some(who) = self.stage.rigs[&s].asking.clone() else { return fail("not_found", "Nobody is asking") };
                if p["give"].as_bool().unwrap_or(false) {
                    if self.recorder.is_some() {
                        return fail("busy", "Cut the take first");
                    }
                    self.release(id);
                    self.grab(&who, &s, now);
                } else {
                    self.stage.rigs.get_mut(&s).unwrap().asking = None;
                }
                Ok(json!({}))
            }
            "rig.engage" => {
                let (s, on) = (mine(self)?, p["on"].as_bool().unwrap_or(true));
                let reviewing = self.stage.timeline.take.as_ref()
                    .is_some_and(|t| self.stage.takes.get(t).is_some_and(|t| t.subjects.contains(&s)));
                if on && reviewing {
                    self.end_review(now);
                }
                let r = self.rigs.get_mut(&s).unwrap();
                r.engage(on, now);
                let out = r.out();
                self.stage.rigs.get_mut(&s).unwrap().engaged = on;
                if let Some(k) = self.conns.get_mut(id).filter(|_| on) {
                    k.last_pose = now; // silence counts from here
                }
                // Nothing moved, so the host is not told. A late echo could undo
                // a change somebody just made in the DCC.
                if let Some(tr) = self.recorder.as_mut().and_then(|r| r.tracks.get_mut(&s)) {
                    tr.pose(now, out);
                }
                Ok(json!({}))
            }
            "rig.config" => {
                let s = mine(self)?;
                let rig = self.stage.rigs.get_mut(&s).unwrap();
                if let Some(v) = p["scale"].as_f64() {
                    rig.scale = v.clamp(0.01, 1000.0);
                }
                if let Some(v) = p["steady"].as_f64() {
                    rig.steady = v.clamp(0.0, 1.0);
                }
                let l = &mut rig.lock;
                for (k, f) in [("pan", &mut l.pan), ("tilt", &mut l.tilt), ("roll", &mut l.roll),
                               ("truck", &mut l.truck), ("boom", &mut l.boom), ("dolly", &mut l.dolly)] {
                    *f = p["lock"][k].as_bool().unwrap_or(*f);
                }
                let tuning = Tuning { scale: rig.scale, steady: rig.steady, lock: rig.lock };
                self.rigs.get_mut(&s).unwrap().tune(tuning, now);
                Ok(json!({}))
            }
            "rig.drive" => {
                let s = mine(self)?;
                let m = |i: usize| p["move"][i].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1000.0, 1000.0);
                let r = self.rigs.get_mut(&s).unwrap();
                r.drive = DVec3::new(m(0), m(1), m(2));
                r.turn = p["turn"].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-720.0, 720.0).to_radians();
                Ok(json!({}))
            }
            "rig.home" => {
                let s = mine(self)?;
                let home = self.rigs[&s].home;
                self.go(&s, home, now);
                Ok(json!({}))
            }
            "mark.set" => {
                let s = self.subject(p)?;
                let sub = self.stage.subjects.get_mut(&s).unwrap();
                let mark = random_id();
                let n = sub.marks.len() + 1;
                let name = p["name"].as_str().map_or(format!("Mark {n}"), String::from);
                sub.marks.insert(mark.clone(), Mark { name });
                let values = sub.channels.iter().map(|c| (c.0.clone(), c.1.value)).collect();
                let pose = self.poses.get(&s).copied().unwrap_or_default();
                self.marks.insert((s, mark.clone()), (pose, values));
                Ok(json!({"id": mark}))
            }
            "mark.go" => {
                let s = self.subject(p)?;
                let key = (s.clone(), need(p, "id")?.to_string());
                let Some((pose, values)) = self.marks.get(&key).cloned() else {
                    return fail("not_found", "That mark is gone");
                };
                self.may_touch(id, role, &s)?;
                self.go(&s, pose, now);
                for (n, v) in values {
                    self.moves.remove(&(s.clone(), n.clone()));
                    self.by_hand(&s, &n, host);
                    let _ = self.set_channel(&s, &n, v, now);
                }
                Ok(json!({}))
            }
            "mark.drop" => {
                let s = self.subject(p)?;
                let mark = need(p, "id")?.to_string();
                self.stage.subjects.get_mut(&s).unwrap().marks.remove(&mark);
                self.marks.remove(&(s, mark));
                Ok(json!({}))
            }
            "channel.set" => {
                let s = self.subject(p)?;
                self.may_touch(id, role, &s)?;
                let v = p["value"].as_f64().ok_or(Fail("bad_request", "`value` must be a number".into()))?;
                let name = need(p, "channel")?;
                self.set_channel(&s, name, v, now)?;
                self.moves.remove(&(s.clone(), name.into()));
                self.by_hand(&s, name, host);
                Ok(json!({}))
            }
            "channel.go" => {
                let (s, name) = (self.subject(p)?, need(p, "channel")?);
                self.may_touch(id, role, &s)?;
                let Some(ch) = self.stage.subjects[&s].channels.get(name).cloned() else {
                    return fail("not_found", format!("No channel called {name}"));
                };
                let v = p["value"].as_f64().filter(|v| v.is_finite()).ok_or(Fail("bad_request", "`value` must be a number".into()))?;
                let to = if ch.max > ch.min { v.clamp(ch.min, ch.max) } else { v };
                let secs = p["time"].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 600.0);
                let log = matches!(name, "focal" | "focus" | "fstop") && ch.value > 0.0 && to > 0.0;
                self.by_hand(&s, name, host);
                self.moves.insert((s, name.into()), Move { from: ch.value, to, t0: now, us: (secs * 1e6).max(1.0), log });
                self.run_moves(now + 1);
                Ok(json!({}))
            }
            "channel.mark" => {
                let (s, name) = (self.subject(p)?, need(p, "channel")?);
                self.may_touch(id, role, &s)?;
                let Some(ch) = self.stage.subjects.get_mut(&s).unwrap().channels.get_mut(name) else {
                    return fail("not_found", format!("No channel called {name}"));
                };
                let v = p["value"].as_f64().filter(|v| v.is_finite()).unwrap_or(ch.value);
                // The lowest free number, like the next strip of tape on the ring.
                let n = (1..).map(|n: u32| n.to_string()).find(|n| !ch.marks.contains_key(n)).unwrap();
                ch.marks.insert(n.clone(), v);
                Ok(json!({"id": n}))
            }
            "channel.unmark" => {
                let (s, name) = (self.subject(p)?, need(p, "channel")?);
                self.may_touch(id, role, &s)?;
                if let Some(ch) = self.stage.subjects.get_mut(&s).unwrap().channels.get_mut(name) {
                    ch.marks.remove(need(p, "id")?);
                }
                Ok(json!({}))
            }
            "focus.set" => {
                let s = self.subject(p)?;
                self.may_touch(id, role, &s)?;
                let able = self.stage.host.as_ref().is_some_and(|h| h.can.iter().any(|c| c == "focus"));
                let f = &mut self.stage.subjects.get_mut(&s).unwrap().focus;
                if !p["mode"].is_null() {
                    let mode: FocusMode = serde_json::from_value(p["mode"].clone()).map_err(|e| Fail("bad_request", e.to_string()))?;
                    if mode != FocusMode::Manual && !host && !able {
                        return fail("unsupported", "Your 3D software cannot do that");
                    }
                    if mode != f.mode {
                        *f = Focus { mode, ..Default::default() };
                    }
                    self.moves.remove(&(s, "focus".into()));
                }
                if host {
                    if let Some(t) = p["target"].as_str() {
                        f.target = t.into();
                    }
                    if let Some(at) = p.get("at") {
                        f.at = serde_json::from_value(at.clone()).unwrap_or(None);
                    }
                    // A distance that was on its way when somebody took the ring comes too late.
                    let following = matches!(f.mode, FocusMode::Auto | FocusMode::Track);
                    if let Some(d) = p["depth"].as_f64().filter(|_| following) {
                        self.set_channel(need(p, "subject")?, "focus", d, now)?;
                    }
                }
                Ok(json!({}))
            }
            "slate.set" => {
                if self.recorder.is_some() {
                    return fail("busy", "The slate is locked while recording");
                }
                let mut next = self.stage.slate.clone();
                if let Some(n) = p["scene"].as_u64() {
                    next.scene = n.clamp(1, 9999) as u32;
                }
                if let Some(t) = p["shot"].as_str() {
                    if t.is_empty() || t.len() > 3 || !t.bytes().all(|b| b.is_ascii_uppercase()) {
                        return fail("bad_request", "A shot is one to three capital letters");
                    }
                    next.shot = t.into();
                }
                if (next.scene, &next.shot) != (self.stage.slate.scene, &self.stage.slate.shot) {
                    next.take = self.next_take(next.scene, &next.shot);
                }
                if let Some(n) = p["take"].as_u64() {
                    next.take = n.clamp(1, 9999) as u32;
                }
                self.stage.slate = next;
                Ok(json!({}))
            }
            "view.open" => {
                let s = self.subject(p)?;
                let height = p["height"].as_u64().unwrap_or(720).clamp(120, 2160) as u32;
                let fps = p["fps"].as_u64().unwrap_or(30).clamp(1, 120) as u32;
                let handle = self.stage.subjects[&s].handle;
                let k = self.conns.get_mut(id).unwrap();
                if k.viewing.insert(s.clone(), (height, fps)).is_none() {
                    k.out.start_video(handle);
                }
                self.conns.get_mut(id).unwrap().shown.remove(&handle);
                self.show(&s, now, now);
                self.count_viewers();
                if let Some(e) = self.encoders.get(&(s, role)) {
                    e.encoder.want_key();
                }
                Ok(json!({"handle": handle}))
            }
            "view.close" => {
                self.conns.get_mut(id).unwrap().viewing.remove(need(p, "subject")?);
                self.count_viewers();
                Ok(json!({}))
            }
            "view.key" => {
                if let Some(e) = self.encoders.get(&(need(p, "subject")?.into(), role)) {
                    e.encoder.want_key();
                }
                Ok(json!({}))
            }
            "motion.open" if !host => {
                let s = self.subject(p)?;
                let handle = self.stage.subjects[&s].handle;
                let k = self.conns.get_mut(id).unwrap();
                k.following.insert(s.clone());
                k.shown.remove(&handle);
                self.show(&s, now, now);
                self.count_viewers();
                Ok(json!({"handle": handle}))
            }
            "motion.close" if !host => {
                self.conns.get_mut(id).unwrap().following.remove(need(p, "subject")?);
                self.count_viewers();
                Ok(json!({}))
            }
            "timeline.play" => {
                if self.recorder.is_some() {
                    return fail("busy", "Cut the take first");
                }
                let (a, b) = self.range();
                let t = &mut self.stage.timeline;
                let from = if t.frame >= b || t.frame < a { a } else { t.frame };
                if t.state == Run::Stopped {
                    t.go(Run::Playing, from, now);
                }
                Ok(json!({}))
            }
            "timeline.pause" => {
                if self.recorder.is_some() {
                    return fail("busy", "Cut the take first");
                }
                let t = &mut self.stage.timeline;
                let f = t.current(now).floor();
                t.go(Run::Stopped, f, now);
                Ok(json!({}))
            }
            "timeline.seek" => {
                if self.recorder.is_some() {
                    return fail("busy", "The timeline is locked while recording");
                }
                let f = p["frame"].as_f64().filter(|f| f.is_finite()).ok_or(Fail("bad_request", "`frame` must be a number".into()))?;
                let t = &mut self.stage.timeline;
                t.go(t.state, f, now);
                self.review(now);
                Ok(json!({}))
            }
            "timeline.set" => {
                self.set_timeline(p, now);
                Ok(json!({}))
            }
            "take.record" => {
                if self.recorder.is_some() {
                    return fail("busy", "Already recording");
                }
                let subjects: Vec<Id> = self.rigs.keys().cloned().collect();
                if subjects.is_empty() {
                    return fail("denied", "Nobody is operating a camera yet");
                }
                if self.stage.timeline.take.is_some() {
                    self.end_review(now);
                }
                let (a, b) = self.range();
                let t = &mut self.stage.timeline;
                let at = t.current(now).floor();
                let start = if at >= b || at < a { a } else { at };
                t.go(Run::Recording, start, now);
                let mut rec = Recorder::new(random_id(), now, start, t.fps);
                rec.tc = ((self.stage.clock + now as i64) % DAY_US) as f64 / 1e6;
                for s in self.to_film(&subjects) {
                    rec.film(&s, &self.takes_dir, self.stage.slate.take);
                }
                self.recorder = Some(rec);
                (self.stage.room.take, self.stage.room.other) = (None, None);
                subjects.iter().for_each(|s| self.track(s, now));
                self.count_viewers();
                Ok(json!({"start": start}))
            }
            "take.cut" => {
                let id = self.cut(now)?;
                Ok(json!({"id": id, "take": self.stage.takes[&id]}))
            }
            "take.play" => {
                if self.recorder.is_some() {
                    return fail("busy", "Cut the take first");
                }
                let take = need(p, "take")?.to_string();
                let Some(info) = self.stage.takes.get(&take).cloned() else {
                    return fail("not_found", "That take is gone");
                };
                let frame = self.stage.timeline.frame;
                let saved: Vec<_> = info.subjects.iter()
                    .map(|s| (s.clone(), (self.poses.get(s).copied().unwrap_or_default(), self.values(s)))).collect();
                let before = self.before.get_or_insert(Before { frame, subjects: HashMap::new() });
                for (s, was) in saved {
                    before.subjects.entry(s).or_insert(was);
                }
                for s in &info.subjects {
                    self.moves.retain(|k, _| k.0 != *s);
                    if let (Some(r), Some(rig)) = (self.rigs.get_mut(s), self.stage.rigs.get_mut(s)) {
                        r.engage(false, now);
                        rig.engaged = false;
                    }
                }
                self.stage.timeline.take = Some(take);
                self.stage.timeline.go(Run::Playing, info.start, now);
                self.review(now);
                Ok(json!({}))
            }
            "take.close" => {
                if self.stage.timeline.take.is_some() {
                    self.end_review(now);
                }
                Ok(json!({}))
            }
            "take.flag" => {
                mine(self)?;
                let what: String = need(p, "why")?.chars().take(60).collect();
                self.flag(&what, now);
                if let Some(s) = self.rig_of(id) {
                    self.hole(&s, id, Why::Tracking, now);
                }
                Ok(json!({}))
            }
            "take.thumb" => {
                use base64::{engine::general_purpose::STANDARD, Engine};
                let Some(f) = self.files.get(need(p, "take")?) else { return fail("not_found", "That take is gone") };
                Ok(json!({"picture": f.thumb(&self.takes_dir).map(|b| STANDARD.encode(b))}))
            }
            "take.edit" => self.edit(p, host),
            "take.drop" => {
                let id = need(p, "take")?;
                if self.stage.timeline.take.as_deref() == Some(id) {
                    self.end_review(now);
                }
                if let Some(f) = self.files.remove(id) {
                    f.trash(&self.takes_dir).map_err(|e| Fail("disk", e.to_string()))?;
                    self.dropped.insert(id.into(), f);
                }
                self.stage.takes.remove(id);
                let room = &mut self.stage.room;
                if [&room.take, &room.other].contains(&&Some(id.to_string())) {
                    (room.take, room.other) = (None, None);
                }
                Ok(json!({}))
            }
            "take.restore" => {
                let id = need(p, "take")?;
                let Some(f) = self.dropped.get(id) else { return fail("not_found", "That take is gone") };
                f.restore(&self.takes_dir).map_err(|e| Fail("disk", e.to_string()))?;
                self.stage.takes.insert(id.into(), f.summary());
                let f = self.dropped.remove(id).unwrap();
                self.files.insert(id.into(), f);
                Ok(json!({}))
            }
            "take.get" => match self.files.get(need(p, "take")?) {
                Some(f) => Ok(serde_json::to_value(f).unwrap()),
                None => fail("not_found", "That take is gone"),
            },
            "stage.publish" if host => self.publish(p, now),
            "subject.put" if host => {
                let s: Subject = serde_json::from_value(p["subject"].clone()).map_err(|e| Fail("bad_request", e.to_string()))?;
                let handle = self.put(need(p, "id")?, s);
                Ok(json!({"handle": handle}))
            }
            "subject.drop" if host => {
                self.drop_subject(need(p, "id")?);
                Ok(json!({}))
            }
            _ if role != Role::Device => self.direct(method, p, now),
            _ => fail("unknown", format!("No method called {method}")),
        }
    }

    fn may_touch(&self, id: &str, role: Role, subject: &str) -> Result<(), Fail> {
        match self.stage.rigs.get(subject).and_then(|r| r.operator.as_deref()) {
            Some(op) if op != id && role == Role::Device => {
                fail("busy", format!("{} is operating {}", self.who(op), self.stage.subjects[subject].name))
            }
            _ => Ok(()),
        }
    }

    fn go(&mut self, s: &str, to: Pose, now: u64) {
        match self.rigs.get_mut(s) {
            Some(r) if r.engaged => r.jump(to, now),
            Some(r) => {
                r.place(to);
                self.emit(s, to, 0, now, now);
            }
            None => self.emit(s, to, 0, now, now),
        }
    }

    // ---- host --------------------------------------------------------------

    fn publish(&mut self, p: &Value, now: u64) -> Reply {
        if let Some(n) = p["name"].as_str() {
            self.file = n.into();
            let own = self.hub.upgrade().and_then(|h| h.identity.settings().name.clone());
            self.stage.name = own.unwrap_or_else(|| n.into());
        }
        if let Some(h) = &mut self.stage.host {
            h.file = self.file.clone();
            if let Some(a) = p["app"].as_str() {
                h.app = a.into();
            }
            h.can = p["can"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        }
        if let Some(d) = p["takes_dir"].as_str().map(PathBuf::from).filter(|d| d.is_absolute() && *d != self.takes_dir) {
            if self.recorder.is_none() {
                self.takes_dir = d;
                self.load_takes();
            }
        }
        self.set_timeline(&p["timeline"], now);
        let subjects: BTreeMap<Id, Subject> = serde_json::from_value(p["subjects"].clone())
            .map_err(|e| Fail("bad_request", e.to_string()))?;
        let gone: Vec<Id> = self.stage.subjects.keys().filter(|k| !subjects.contains_key(*k)).cloned().collect();
        gone.iter().for_each(|s| self.drop_subject(s));
        // New subjects get handles in the order the host lists them: that order is what people see.
        let mut subjects = subjects;
        let mut handles = Map::new();
        for id in p["subjects"].as_object().into_iter().flat_map(|o| o.keys()) {
            if let Some(s) = subjects.remove(id) {
                handles.insert(id.clone(), json!(self.put(id, s)));
            }
        }
        Ok(json!({"handles": handles}))
    }

    fn put(&mut self, id: &str, mut s: Subject) -> u16 {
        match self.stage.subjects.get_mut(id) {
            Some(old) => {
                s.handle = old.handle;
                s.marks = std::mem::take(&mut old.marks);
                s.focus = std::mem::take(&mut old.focus);
                for (n, ch) in &mut s.channels {
                    ch.marks = old.channels.remove(n).map(|c| c.marks).unwrap_or_default();
                }
            }
            None => {
                s.handle = self.next_handle;
                self.next_handle = self.next_handle.checked_add(1).unwrap_or(1);
                s.marks.clear();
                s.channels.values_mut().for_each(|c| c.marks.clear());
            }
        }
        let h = s.handle;
        self.stage.subjects.insert(id.into(), s);
        h
    }

    fn drop_subject(&mut self, id: &str) {
        self.stage.subjects.remove(id);
        self.stage.rigs.remove(id);
        self.rigs.remove(id);
        self.poses.remove(id);
        self.marks.retain(|k, _| k.0 != id);
        self.moves.retain(|k, _| k.0 != id);
        self.conns.values_mut().for_each(|k| { k.viewing.remove(id); k.following.remove(id); });
        self.count_viewers();
    }

    fn set_timeline(&mut self, p: &Value, now: u64) {
        let t = &mut self.stage.timeline;
        let frame = t.current(now);
        if let Some(v) = p["fps"].as_f64().filter(|v| (1.0..=240.0).contains(v)) {
            // Changing speed mid-recording would tear the take.
            if self.recorder.is_none() && v != t.fps {
                t.fps = v;
                t.go(t.state, frame, now);
            }
        }
        if let Some(v) = p["start"].as_f64() {
            t.start = v;
        }
        if let Some(v) = p["end"].as_f64() {
            t.end = v.max(t.start);
        }
        if let Some(v) = p["loop"].as_bool() {
            t.looping = v;
        }
        if let Some(v) = p["autocut"].as_bool() {
            t.autocut = v;
        }
    }

    // ---- takes and timeline ------------------------------------------------

    fn load_takes(&mut self) {
        self.files = load_all(&self.takes_dir).into_iter().map(|t| (t.id.clone(), t)).collect();
        self.stage.takes = self.files.iter().map(|(k, v)| (k.clone(), v.summary())).collect();
        self.stage.timeline.take = None;
        (self.stage.room.take, self.stage.room.other) = (None, None);
        self.before = None;
        self.dropped.clear();
        self.stage.titles = std::fs::read(self.takes_dir.join(TITLES)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Carry on with the slate of the last session.
        if let Some(t) = self.stage.takes.values().max_by_key(|t| (t.created, t.number)).cloned() {
            self.stage.slate = Slate { take: self.next_take(t.scene, &t.shot), scene: t.scene, shot: t.shot };
        } else {
            self.stage.slate = Slate::default();
        }
    }

    fn next_take(&self, scene: u32, shot: &str) -> u32 {
        self.stage.takes.values().filter(|t| t.scene == scene && t.shot == shot).map(|t| t.number).max().unwrap_or(0) + 1
    }

    fn range(&self) -> (f64, f64) {
        let t = &self.stage.timeline;
        match t.take.as_ref().and_then(|t| self.stage.takes.get(t)) {
            Some(k) => (k.start, k.start + k.frames.saturating_sub(1) as f64),
            None => (t.start, t.end),
        }
    }

    fn cut(&mut self, now: u64) -> Result<Id, Fail> {
        let Some(mut rec) = self.recorder.take() else { return fail("denied", "Nothing is recording") };
        let films = std::mem::take(&mut rec.films);
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let start = rec.start;
        let file = rec.finish(&self.stage.slate, now, created);
        let id = file.id.clone();
        for (subject, (name, film)) in films {
            self.finishing += 1;
            let (hub, take) = (self.hub.clone(), id.clone());
            film.finish(file.info.frames, move |ok| {
                if let Some(hub) = hub.upgrade() {
                    hub.lock().film_done(&take, &subject, name, ok);
                    hub.touch();
                }
            });
        }
        // Keep the take in memory even if the disk refuses it.
        let saved = file.save(&self.takes_dir);
        self.stage.slate.take += 1;
        self.stage.takes.insert(id.clone(), file.summary());
        self.files.insert(id.clone(), file);
        self.stage.timeline.go(Run::Stopped, start, now);
        self.count_viewers();
        match saved {
            Ok(()) => Ok(id),
            Err(e) => fail("disk", format!("The take is in memory but was not saved: {e:#}")),
        }
    }

    fn end_review(&mut self, now: u64) {
        let t = &mut self.stage.timeline;
        t.take = None;
        let f = t.current(now).floor();
        let before = self.before.take();
        t.go(Run::Stopped, before.as_ref().map_or(f, |b| b.frame), now);
        self.review_frame = None;
        // Playing a take is a look back, not a change. Everything returns to where it was.
        for (s, (pose, values)) in before.into_iter().flat_map(|b| b.subjects) {
            if !self.stage.subjects.contains_key(&s) || self.stage.rigs.get(&s).is_some_and(|r| r.engaged) {
                continue;
            }
            self.go(&s, pose, now);
            for (n, v) in values {
                let _ = self.set_channel(&s, &n, v, now);
            }
        }
    }

    /// Put reviewed subjects where the take says they are at this frame.
    fn review(&mut self, now: u64) {
        let Some(f) = self.stage.timeline.take.as_ref().and_then(|t| self.files.get(t)) else { return };
        let i = (self.stage.timeline.current(now) - f.info.start).floor().max(0.0) as usize;
        self.review_frame = Some(i as i64);
        let mut moves = vec![];
        for (s, tr) in &f.subjects {
            if self.stage.rigs.get(s).is_some_and(|r| r.engaged) {
                continue; // someone took over: live wins, the rest keeps playing
            }
            let values: Vec<_> = tr.channels.iter()
                .filter_map(|(n, v)| Some((n.clone(), *v.get(i).or(v.last())?)))
                .collect();
            moves.push((s.clone(), tr.pose_at(i), values));
        }
        for (s, pose, values) in moves {
            if let Some(p) = pose {
                if let Some(r) = self.rigs.get_mut(&s) {
                    r.place(p);
                }
                self.emit(&s, p, 0, now, now);
            }
            for (n, v) in values {
                let _ = self.set_channel(&s, &n, v, now);
            }
        }
    }

    fn run_moves(&mut self, now: u64) -> bool {
        let steps: Vec<_> = self.moves.iter().map(|(k, m)| (k.clone(), m.at(now))).collect();
        for ((s, name), (v, done)) in &steps {
            if self.set_channel(s, name, *v, now).is_err() || *done {
                self.moves.remove(&(s.clone(), name.clone()));
            }
        }
        !steps.is_empty()
    }

    /// Returns true while the timeline needs regular attention.
    fn run_timeline(&mut self, now: u64) -> bool {
        let (a, b) = self.range();
        let t = &mut self.stage.timeline;
        if t.state == Run::Recording && t.autocut {
            if t.current(now) >= b + 1.0 {
                if let Err(e) = self.cut(now) {
                    eprintln!("motionstage: {}", e.1);
                }
            }
            return true;
        }
        if t.state != Run::Playing {
            return false;
        }
        let f = t.current(now);
        if f >= b + 1.0 {
            if t.looping {
                t.go(Run::Playing, a, now);
            } else {
                t.go(Run::Stopped, b, now);
            }
        }
        let i = (t.current(now) - a).floor() as i64;
        if t.take.is_some() && self.review_frame != Some(i) {
            self.review(now);
        }
        true
    }

    fn chores(&mut self, now: u64) {
        let seen: Vec<Id> = self.poses.keys().cloned().collect();
        seen.iter().for_each(|s| self.show(s, now, now));
        let expired: Vec<Id> = self.gone.iter().filter(|g| now - g.1 > GRACE_US).map(|g| g.0.clone()).collect();
        for id in expired {
            self.gone.remove(&id);
            self.stage.clients.remove(&id);
            self.release(&id);
            if self.host.as_deref() == Some(&*id) {
                self.host = None;
                self.stage.host = None;
                let all: Vec<Id> = self.stage.subjects.keys().cloned().collect();
                all.iter().for_each(|s| self.drop_subject(s));
            }
        }
        self.encoders.values().for_each(|e| e.encoder.recover());
        for (id, k) in self.conns.iter().filter(|k| k.1.role == Role::Device) {
            let moving = self.stage.rigs.values().any(|r| r.engaged && r.operator.as_deref() == Some(id));
            self.signals.of(id).silent = moving && now - k.last_pose > GAP_US;
        }
        let online = self.conns.iter().filter(|k| k.1.role == Role::Device).map(|(id, k)| (id.clone(), k.out.take_seen())).collect();
        self.signals.tick(&online, now);
    }
}
